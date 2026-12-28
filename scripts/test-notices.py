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
            if args[args.index('-e') + 1] == 'normal,build':
                return 'molt v0.1.0\nalpha v1.0.0\nunused v1.0.0\n'
            self.assertEqual(args[args.index('-e') + 1], 'normal')
            target = args[args.index('--target') + 1]
            extra = {'left': 'one v1.0.0 (proc-macro)', 'right': 'one v2.0.0'}[target]
            return f'molt v0.1.0 (path with spaces)\nalpha v1.0.0\n{extra}\nalpha v1.0.0 (*)\n'

        with patch.object(notices, 'TARGETS', ['right', 'left']), patch.object(notices, 'cargo', cargo):
            self.assertEqual(list(notices.dependencies()), ['alpha 1.0.0', 'one 1.0.0', 'one 2.0.0'])

    def test_only_named_binding_inputs_from_target_build_tree(self):
        self.crate('gl_generator')
        self.crate('khronos_api')
        self.crate('khronos_api', '2.0.0')
        self.crate('cc')

        def cargo(command, *args):
            if command == 'metadata':
                return json.dumps({'packages': list(self.packages.values())})
            self.assertIn('--offline', args)
            tree = 'molt v0.1.0\nalpha v1.0.0\n'
            if args[args.index('-e') + 1] == 'normal,build':
                tree += 'cc v1.0.0\ngl_generator v1.0.0\nkhronos_api v1.0.0\n'
            return tree

        with patch.object(notices, 'cargo', cargo):
            self.assertEqual(list(notices.dependencies()), ['alpha 1.0.0', 'gl_generator 1.0.0', 'khronos_api 1.0.0'])

    def test_missing_license_even_with_notices_and_nested_terms(self):
        (self.alpha / 'NOTICE').write_bytes(b'Credit')
        (self.alpha / 'license.rs').write_bytes(b'// Copyright A\n// Permission to use ...')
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

    def objc2_entry(self, name='objc2', version='0.6.5', kinds=('MIT',)):
        (self.alpha / 'LICENSE').write_bytes(b'alpha text')
        path = self.crate(name, version)
        crate = f'{name} {version}'
        repo = 'https://github.com/madsmtm/objc2'
        self.packages[crate].update(repository=repo, license='MIT' if len(kinds) == 1 else 'Zlib OR Apache-2.0 OR MIT')
        revision = 'a' * 40
        (path / '.cargo_vcs_info.json').write_text(json.dumps({'git': {'sha1': revision}}))
        (self.saved / 'objc2').mkdir()

        def file(filename):
            key = 'objc2/' + filename
            data = f'sample {filename}\n'.encode()
            (self.saved / key).write_bytes(data)
            return key, hashlib.sha256(data).hexdigest()

        return dict(crates=[crate], source=f'{repo}/blob/{revision}', notice_only=True,
                    files=dict([file('LICENSE.md')]),
                    later=dict(source=notices.OBJC2_LATER,
                               files=dict(file(f'LICENSE-{kind}.txt') for kind in kinds)))

    def test_later_text_requires_both_the_release_and_the_explicit_later_pin(self):
        entry = self.objc2_entry()
        with self.assertRaisesRegex(ValueError, 'objc2 0.6.5: missing license'):
            self.generate()
        self.index.write_text(json.dumps([entry]))
        output = self.generate().decode()
        self.assertIn('sample LICENSE.md', output)
        self.assertIn('sample LICENSE-MIT.txt', output)
        self.assertIn(entry['source'] + '/LICENSE.md', output)
        self.assertIn('later commit (release ' + 'a' * 40 + ') | ' + notices.OBJC2_LATER, output)
        for change, reason in [
            ({'files': {}}, 'release explanation'),
            ({'source': notices.OBJC2_LATER}, 'index source'),
            ({'later': {}}, 'later license'),
            ({'later': {**entry['later'], 'source': entry['source']}}, 'later license'),
        ]:
            self.index.write_text(json.dumps([{**entry, **change}]))
            with self.assertRaisesRegex(ValueError, 'objc2 0.6.5: .*' + reason):
                self.generate()
        self.index.write_text(json.dumps([entry]))
        (self.saved / 'objc2/LICENSE-MIT.txt').write_bytes(b'changed')
        with self.assertRaisesRegex(ValueError, 'objc2 0.6.5: SHA-256'):
            self.generate()

    def test_later_source_cannot_follow_an_update_or_another_crate(self):
        entry = self.objc2_entry(version='0.6.6')
        self.index.write_text(json.dumps([entry]))
        with self.assertRaisesRegex(ValueError, 'objc2 0.6.6: later license source not allowed'):
            self.generate()
        self.store(later=entry['later'])
        with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: later license source not allowed'):
            self.generate()

    def test_later_text_cannot_be_listed_as_a_release_file(self):
        entry = self.objc2_entry()
        self.store(files=entry['later']['files'])
        with self.assertRaisesRegex(ValueError, 'alpha 1.0.0: .*explicit later source'):
            self.generate()

    def test_all_three_later_texts_required_for_dispatch2(self):
        entry = self.objc2_entry('dispatch2', '0.3.1', ('ZLIB', 'APACHE', 'MIT'))
        self.index.write_text(json.dumps([entry]))
        self.assertEqual(self.generate().count(b'sample LICENSE-'), 3)
        del entry['later']['files']['objc2/LICENSE-ZLIB.txt']
        self.index.write_text(json.dumps([entry]))
        with self.assertRaisesRegex(ValueError, 'dispatch2 0.3.1: .*later license'):
            self.generate()

    def test_dispatch_exception_is_for_one_release_only(self):
        (self.alpha / 'LICENSE').write_bytes(b'alpha text')
        path = self.crate('dispatch', '0.2.0')
        self.packages['dispatch 0.2.0']['repository'] = 'http://github.com/SSheldon/rust-dispatch'
        vcs = path / '.cargo_vcs_info.json'
        vcs.write_text(json.dumps({'git': {'sha1': notices.DISPATCH_RELEASE}}))
        output = self.generate().decode()
        self.assertIn('dispatch 0.2.0 | MIT | https://github.com/SSheldon/rust-dispatch/tree/'
                      + notices.DISPATCH_RELEASE + ' | The project publishes no license text.', output)
        self.assertEqual(output.count('dispatch 0.2.0'), 1)
        self.assertNotIn('Copyright', output)
        vcs.write_text(json.dumps({'git': {'sha1': 'b' * 40}}))
        with self.assertRaisesRegex(ValueError, 'dispatch 0.2.0: missing license'):
            self.generate()
        vcs.write_text(json.dumps({'git': {'sha1': notices.DISPATCH_RELEASE}}))
        for name, version in [('dispatch', '0.2.1'), ('other', '0.2.0')]:
            with self.subTest(name=name, version=version):
                key = f'{name} {version}'
                self.packages[key] = dict(self.packages['dispatch 0.2.0'], name=name, version=version)
                with self.assertRaisesRegex(ValueError, f'{key}: missing license'):
                    self.generate()
                del self.packages[key]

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

    def test_source_grants_and_separate_short_notice_in_any_crate(self):
        (self.alpha / 'LICENSE').write_bytes(b'wrapper')
        src = self.alpha / 'src'
        src.mkdir()
        first = '// Copyright A\n// Permission is hereby granted ...\n// End of grant  \n'
        short = '// W3C short notice\n// Copyright B\n'
        other = '/* Copyright C\n * Redistribution and use ...\n * End of conditions */'
        (src / 'sample.rs').write_bytes((first + '\n' + short + '\nfn f() {}\n' + other).encode())
        (src / 'another.c').write_bytes((first.replace('\n', '\r\n') + '//! unrelated documentation\nint i;').encode())
        (src / 'nested.h').write_bytes(b'    // Copyright D\n    // Permission to use ...')
        (src / 'unrelated.rs').write_bytes(b'// Copyright E\nfn unrelated() {}\n// Permission to use ...\n')
        data = self.generate().decode()
        for text in (first, short, other, 'Copyright D'):
            self.assertEqual(data.count(text), 1)
        self.assertIn('src/another.c', data)
        self.assertIn('src/sample.rs', data)
        self.assertNotIn('Copyright E', data)
        self.assertNotIn('fn f()', data)
        self.assertNotIn('unrelated documentation', data)

    def test_included_sources_do_not_depend_on_a_filename_allowlist(self):
        (self.alpha / 'LICENSE').write_bytes(b'wrapper')
        header = b'/* Copyright A\n * Permission to use ... */'
        for filename in ('limbs.inl', 'webgl.idl', 'Makefile', 'other.custom'):
            (self.alpha / filename).write_bytes(header)
        (self.alpha / 'data.bin').write_bytes(b'\0\xff' + header)
        output = self.generate()
        self.assertEqual(output.count(header), 1)
        for filename in ('limbs.inl', 'webgl.idl', 'Makefile', 'other.custom'):
            self.assertIn(f'alpha 1.0.0 | {filename} (notice 1)'.encode(), output)
        self.assertNotIn(b'data.bin', output)

    def test_third_party_notices_and_required_apple_file(self):
        (self.alpha / 'LICENSE').write_bytes(b'wrapper')
        (self.alpha / 'third-party.txt').write_bytes(b'Additional terms')
        security = self.crate('security-framework')
        (security / 'LICENSE').write_bytes(b'crate terms')
        with self.assertRaisesRegex(ValueError, 'security-framework 1.0.0: missing bundled.*THIRD_PARTY'):
            self.generate()
        (security / 'THIRD_PARTY').write_bytes(b'Adapted documentation')
        data = self.generate()
        self.assertIn(b'Adapted documentation', data)
        self.assertIn(b'Additional terms', data)

    def test_licenses_directory_includes_files_named_for_their_terms(self):
        (self.alpha / 'LICENSE').write_bytes(b'wrapper')
        folder = self.alpha / 'vendor/LICENSES'
        folder.mkdir(parents=True)
        (folder / 'BSD-3-Clause.txt').write_bytes(b'Vendor terms')
        self.assertIn(b'alpha 1.0.0 | vendor/LICENSES/BSD-3-Clause.txt\n\nVendor terms', self.generate())

    def test_khronos_registry_comments_are_required_and_keep_only_the_notices(self):
        (self.alpha / 'LICENSE').write_bytes(b'alpha')
        root = self.crate('khronos_api')
        (root / 'LICENSE').write_bytes(b'wrapper')
        for registry in ('gl', 'glx', 'wgl'):
            path = root / f'api/xml/{registry}.xml'
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(f'<registry><comment>Copyright {registry}\nLicensed under the Apache License'
                            '</comment><command>unrelated</command></registry>')
        egl = root / 'api_egl/api/egl.xml'
        with self.assertRaisesRegex(ValueError, 'khronos_api 1.0.0: missing bundled.*egl.xml'):
            self.generate()
        egl.parent.mkdir(parents=True)
        egl.write_bytes(b'<registry><!-- Copyright only --></registry>')
        with self.assertRaisesRegex(ValueError, 'khronos_api 1.0.0: .*egl.xml'):
            self.generate()
        egl.write_bytes(b'<registry><!-- Copyright egl\nPermission is hereby granted ... -->'
                        b'<!-- unrelated --></registry>')
        output = self.generate()
        for registry in ('gl', 'glx', 'wgl', 'egl'):
            self.assertIn(f'Copyright {registry}\n'.encode(), output)
        self.assertIn(b'Permission is hereby granted ...', output)
        self.assertEqual(output.count(b'Licensed under the Apache License'), 3)
        self.assertNotIn(b'unrelated', output)

    def test_toolchain_mismatch_names_committed_and_active_versions(self):
        path = self.root / 'THIRD-PARTY-NOTICES.txt'
        old = b'Rust standard library | rustc 1.101.0 (abc) | project\r\n'
        path.write_bytes(old)
        with self.assertRaisesRegex(ValueError, r'rustc 1\.101\.0 .*rustc 1\.100\.1'):
            notices.check(path, old.replace(b'1.101.0', b'1.100.1').replace(b'\r\n', b'\n'))
        self.assertEqual(path.read_bytes(), old)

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
        original = report.read_bytes()
        for malformed in (original.replace(b'</pre>', b''), original + b'<pre>extra</pre>',
                          original + b'<details>extra</details>'):
            with self.subTest(malformed=malformed):
                report.write_bytes(malformed)
                with self.assertRaisesRegex(ValueError, 'demo: unrecognized Rust notice'):
                    notices.rust_notices(self.root, defaultdict(list))


if __name__ == '__main__':
    unittest.main()
