"""Offline checks for the notice generator, with synthetic crate sources only."""
from collections import defaultdict
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import notices


class Notices(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix='notice tests ')
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.saved = self.root / 'licenses'
        self.saved.mkdir()
        self.index = self.saved / 'index.json'
        self.index.write_bytes(b'[]')
        self.packages = {}
        self.alpha = self.crate('alpha')

    def crate(self, name, version='1.0.0'):
        path = self.root / f'{name}-{version}'
        path.mkdir()
        self.packages[f'{name} {version}'] = dict(
            name=name, version=version, license='MIT', manifest_path=str(path / 'Cargo.toml'),
            repository=f'https://github.com/example/{name}')
        return path

    def store(self, **overrides):
        revision = 'a' * 40
        vcs = {'git': {'sha1': revision}}
        (self.alpha / '.cargo_vcs_info.json').write_text(json.dumps(vcs))
        data = b'synthetic text  \r\n'
        (self.saved / 'LICENSE').write_bytes(data)
        entry = dict(crates=['alpha 1.0.0'], files={'LICENSE': hashlib.sha256(data).hexdigest()},
                     source=f'https://github.com/example/alpha/blob/{revision}')
        self.index.write_text(json.dumps([{**entry, **overrides}]))
        return self.saved / 'LICENSE'

    def generate(self):
        return notices.render(*notices.collect(self.packages, self.saved))

    def test_locked_target_union_excludes_metadata_only_crates(self):
        self.crate('one')
        self.crate('one', '2.0.0')
        self.crate('unused')

        def cargo(command, *args):
            if command == 'metadata':
                return json.dumps({'packages': list(self.packages.values())})
            self.assertEqual(command, 'tree')
            self.assertEqual(args[args.index('-e') + 1], 'normal')
            target = args[args.index('--target') + 1]
            extra = {'left': 'one v1.0.0 (proc-macro)', 'right': 'one v2.0.0'}[target]
            return f'molt v0.1.0 (path with spaces)\nalpha v1.0.0\n{extra}\nalpha v1.0.0 (*)\n'

        with patch.object(notices, 'TARGETS', ['right', 'left']), patch.object(notices, 'cargo', cargo):
            self.assertEqual(list(notices.dependencies()), ['alpha 1.0.0', 'one 1.0.0', 'one 2.0.0'])

    def test_missing_license_even_with_notices_and_nested_terms(self):
        (self.alpha / 'NOTICE').write_bytes(b'Credit')
        (self.alpha / 'vendor').mkdir()
        (self.alpha / 'vendor/LICENSE').write_bytes(b'Only for the vendor')
        with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: missing license'):
            self.generate()

    def test_empty_license(self):
        (self.alpha / 'LICENSE').write_bytes(b'\r\n ')
        with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: empty'):
            self.generate()

    def test_links_alone_are_not_a_license(self):
        self.store(notice_only=True)
        with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: missing license'):
            self.generate()

    def test_stale_index_even_if_new_crate_has_its_own_text(self):
        self.store(crates=['alpha 0.9.0'])
        (self.alpha / 'LICENSE').write_bytes(b'new')
        with self.assertRaisesRegex(ValueError, 'alpha 0.9.0: index version'):
            self.generate()

    def test_wrong_source_commit(self):
        self.store(source='https://github.com/example/alpha/blob/' + 'b' * 40)
        with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: index source'):
            self.generate()

    def test_stored_checksum_is_over_original_bytes(self):
        path = self.store()
        self.assertIn(b'synthetic text  \n', self.generate())
        path.write_bytes(path.read_bytes().replace(b'\r\n', b'\n'))
        with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: SHA-256'):
            self.generate()
        path.unlink()
        with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: missing stored'):
            self.generate()

    def test_unknown_expression_even_with_known_parts(self):
        (self.alpha / 'LICENSE').write_bytes(b'example')
        self.packages['alpha 1.0.0']['license'] = 'MIT AND ISC'
        with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: unreviewed.*MIT AND ISC'):
            self.generate()

    def test_whole_text_grouping_preserves_different_copyrights(self):
        beta = self.crate('beta')
        other = self.crate('beta', '2.0.0')
        first = 'Copyright Anna\nCopyright Zoë  \nSame body\n'
        second = 'Copyright Anna\nCopyright Jia\nSame body\n'
        (self.alpha / 'LICENSE').write_bytes(first.encode())
        (beta / 'license-mit').write_bytes(first.replace('\n', '\r\n').encode())
        (other / 'LICENSE').write_bytes(second.encode())
        (other / 'NOTICE.txt').write_bytes(b'Additional credit')
        data = self.generate()
        self.packages = dict(reversed(self.packages.items()))
        self.assertEqual(data, self.generate())
        self.assertNotIn(b'\r', data)
        self.assertEqual(data.count(first.encode()), 1)
        self.assertEqual(data.count(second.encode()), 1)
        self.assertEqual(data.count(b'Copyright Anna'), 2)
        self.assertIn(b'alpha 1.0.0 | LICENSE\nbeta 1.0.0 | license-mit', data)
        self.assertIn(b'beta 2.0.0 | MIT | https://github.com/example/beta', data)
        self.assertIn(b'Additional credit', data)

    def test_missing_bundled_terms(self):
        (self.alpha / 'LICENSE').write_bytes(b'wrapper')
        with patch.dict(notices.BUNDLED, {'alpha': {'vendor/COPYING'}}):
            with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: missing bundled.*vendor/COPYING'):
                self.generate()
            (self.alpha / 'vendor').mkdir()
            (self.alpha / 'vendor/COPYING').write_bytes(b'covered component')
            self.assertIn(b'covered component', self.generate())

    def test_bundled_source_and_protocol_headers(self):
        self.packages['alpha 1.0.0']['name'] = 'ring'
        (self.alpha / 'vendor.c').write_bytes(b'/* Copyright J */\n/* Copyright K\n * sample terms */\nint i;')
        (self.alpha / 'vendor.rs').write_bytes(b'// Copyright L\n// sample terms\n\nfn test() {}')
        headers = notices.crate_texts(self.packages['alpha 1.0.0'])
        self.assertIn('/* Copyright J */', headers.values())
        self.assertIn('/* Copyright K\n * sample terms */', headers.values())
        self.assertIn('// Copyright L\n// sample terms\n', headers.values())
        self.packages['alpha 1.0.0']['name'] = 'wayland-demo'
        (self.alpha / 'proto.xml').write_bytes(b'<protocol><copyright>A</copyright><copyright>B</copyright></protocol>')
        self.assertCountEqual(notices.crate_texts(self.packages['alpha 1.0.0']).values(), ['A', 'B'])

    def test_missing_or_stale_output(self):
        path = self.root / 'THIRD-PARTY-NOTICES.txt'
        for data in (None, b'old', b''):
            if data is not None:
                path.write_bytes(data)
            with self.assertRaisesRegex(ValueError, 'python3 scripts/notices.py'):
                notices.check(path, b'new\n')
        path.write_bytes(b'new\r\n')
        notices.check(path, b'new\n')

    def test_toolchain_inventory_keeps_authors_and_verbatim_text(self):
        for name in ('MIT', 'Apache-2.0', 'LLVM-exception', 'Unicode-3.0', 'BSD-2-Clause'):
            (self.saved / f'{name}.txt').write_bytes(b'example')
        report = self.root / 'COPYRIGHT-library.html'
        report.write_bytes(b'<h2 id="in-tree-files">Credits</h2><h3>demo</h3><p>Author Name</p>'
                           b'<details><summary><code>NOTICE</code></summary>\n'
                           b'<pre>\nCopyright A &amp; B  \n\n                </pre></details>')
        texts = defaultdict(list)
        inventory = notices.rust_notices(self.root, texts)
        self.assertIn('Author Name', inventory)
        self.assertIn('Copyright A & B  \n', texts)
        report.write_bytes(report.read_bytes().replace(b'</pre>', b''))
        with self.assertRaisesRegex(ValueError, 'demo: unrecognized Rust notice'):
            notices.rust_notices(self.root, defaultdict(list))


if __name__ == '__main__':
    unittest.main()
