"""Exercise the macOS signing steps offline. Never use a real identity, keychain or Apple's service."""
import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('sign_macos', Path(__file__).with_name('sign-macos.py'))
sign = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sign)

IDENTITY = 'Developer ID Application: Test Person (TESTTEAM01)'
COMMIT = 'c' * 40
NUMBER = 'submission-1'
BINARY = 'Molt.app/Contents/MacOS/molt'


class SignMac(unittest.TestCase):
    """A zip is a folder's one executable, so that the fake ditto can copy it."""

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        (self.root / 'Cargo.toml').write_text('[package]\nversion = "9.9.9"\n')
        self.folder = self.root / 'dist' / sign.TARGET
        self.folder.mkdir(parents=True)
        self.package = self.folder / f'molt-v9.9.9-{sign.TARGET}.zip'
        self.package.write_bytes(b'program')
        self.build(signing='ad-hoc')
        self.work = self.root / 'dist/signed' / COMMIT
        self.release = self.work / 'release'
        self.calls = []
        self.fail = None
        self.status = ['Accepted']
        self.log = {}
        self.dirty = ''
        for name, new in [('sign_macos.ROOT', self.root), ('sign_macos.output', self.git),
                          ('subprocess.run', self.run_tool), ('subprocess.check_output', self.ask)]:
            target = patch.object(sign, name.split('.')[1], new) if name.startswith('sign') else patch(name, new)
            self.enterContext(target)
        self.enterContext(patch('builtins.print'))

    def build(self, **changes):
        info = dict(version='9.9.9', target=sign.TARGET, commit=COMMIT, dirty=False, rustc='test',
                    package=self.package.name, executable_sha256='0' * 64)
        info.update(changes)
        (self.folder / 'build.json').write_text(json.dumps(info))
        sign.write_sums(self.package, self.folder / 'build.json')

    def git(self, *args):
        return self.dirty if 'status' in args else COMMIT

    def run_tool(self, args, check=False, **_):
        args = [str(a) for a in args]
        name = ' '.join(args[:3]) if args[0] == 'xcrun' else args[0]
        self.calls.append(name)
        if self.fail and name.startswith(self.fail):
            raise sp.CalledProcessError(1, name)
        if args[:2] == ['ditto', '-x']:
            binary = Path(args[-1]) / BINARY
            binary.parent.mkdir(parents=True)
            shutil.copyfile(args[-2], binary)
        elif args[:2] == ['ditto', '-c']:
            shutil.copyfile(Path(args[-2]).parent / BINARY, args[-1])
        elif args[:2] == ['codesign', '--force']:
            self.assertEqual(args[args.index('--sign') + 1], IDENTITY)
            self.assertIn('runtime', args)
            with (Path(args[-1]).parent / BINARY).open('ab') as binary:
                binary.write(b' signed')

    def ask(self, args, **_):
        action = args[2]
        self.calls.append(action)
        if action == 'submit':
            return json.dumps({'id': NUMBER})
        if action == 'info':
            return json.dumps({'status': self.status.pop(0)})
        upload = hashlib.sha256((self.work / 'upload.zip').read_bytes()).hexdigest()
        return json.dumps({'jobId': NUMBER, 'status': 'Accepted', 'sha256': upload, **self.log})

    def sign(self):
        sign.main(IDENTITY, 'test-profile')

    def refuse(self, reason):
        with self.assertRaisesRegex(SystemExit, reason):
            self.sign()
        self.assertFalse(self.release.exists())

    def test_accepted_package_has_matching_metadata_and_sums(self):
        self.sign()
        package, manifest = self.release / self.package.name, self.release / 'build.json'
        info = json.loads(manifest.read_text())
        self.assertEqual(package.read_bytes(), b'program signed')
        self.assertEqual((info['signing'], info['commit'], info['rustc']), ('developer-id', COMMIT, 'test'))
        self.assertEqual(info['executable_sha256'], hashlib.sha256(b'program signed').hexdigest())
        self.assertEqual((self.release / 'SHA256SUMS').read_text(),
                         ''.join(f'{sign.digest(p)}  {p.name}\n' for p in (package, manifest)))
        # The publisher checks run on the app and again on what comes out of the final package.
        self.assertEqual(self.calls.count('spctl'), 2)
        self.assertLess(self.calls.index('log'), self.calls.index('xcrun stapler staple'))
        self.refuse_second_run()

    def refuse_second_run(self):
        before = len(self.calls)
        with self.assertRaisesRegex(SystemExit, 'already holds'):
            self.sign()
        self.assertEqual(len(self.calls), before)

    def test_wrong_source_stops_before_signing(self):
        self.dirty = ' M src/main.rs'
        self.refuse('working tree has changes')
        self.dirty = ''
        for changes, reason in [({'dirty': True}, 'not from this commit'), ({'commit': 'd' * 40}, 'not from this commit'),
                                ({'signing': 'developer-id'}, 'not the development package'),
                                ({'target': 'x86_64-apple-darwin'}, 'not the development package')]:
            self.build(signing=changes.pop('signing', 'ad-hoc'), **changes)
            self.refuse(reason)
        self.build(signing='ad-hoc')
        self.package.write_bytes(b'replaced')
        self.refuse('changed after it was built')
        self.assertEqual(self.calls, [])

    def test_only_a_developer_id_application_identity(self):
        for identity in ['', '-', 'Apple Development: Test Person (TESTTEAM01)',
                         'Developer ID Installer: Test Person (TESTTEAM01)', 'Developer ID Application: Test Person']:
            with self.assertRaisesRegex(SystemExit, 'identity must read'):
                sign.main(identity, 'test-profile')
        self.assertEqual(self.calls, [])

    def test_rejection_keeps_the_reason_and_the_next_run_submits_again(self):
        self.status = ['Rejected', 'Accepted']
        self.log = {'status': 'Rejected', 'statusCode': 7000, 'statusSummary': 'Team is not yet configured'}
        self.refuse('Rejected: Team is not yet configured .code 7000.')
        self.assertNotIn('xcrun stapler staple', self.calls)
        self.assertEqual(json.loads((self.work / f'rejected-{NUMBER}.json').read_text())['statusCode'], 7000)
        self.log = {}
        self.sign()
        self.assertEqual(self.calls.count('submit'), 2)

    def test_unfinished_check_continues_with_the_same_submission(self):
        self.status = ['In Progress', 'Accepted']
        self.refuse('still checking')
        self.sign()
        self.assertEqual((self.calls.count('submit'), self.calls.count('codesign')), (1, 4))
        self.assertTrue(self.release.exists())

    def test_acceptance_of_another_file_is_refused(self):
        for log in [{'sha256': 'a' * 64}, {'jobId': 'other'}, {'status': 'Invalid'}, {'sha256': None}]:
            self.status = ['Accepted']
            self.log = log
            self.refuse('another file')
        self.assertNotIn('xcrun stapler staple', self.calls)

    def test_malformed_replies_stop(self):
        for reply in ['', 'not json', '[]', '{}', '{"id": ""}', '{"id": 7}']:
            with patch('subprocess.check_output', return_value=reply):
                self.refuse('unexpected reply|no submission number')
        self.assertFalse((self.work / 'submission.json').exists())

    def test_failed_ticket_or_gatekeeper_leaves_no_package(self):
        for tool in ['xcrun stapler staple', 'xcrun stapler validate', 'spctl']:
            self.fail = tool
            self.status = ['Accepted']
            with self.assertRaises(sp.CalledProcessError):
                self.sign()
            self.assertFalse(self.release.exists())


if __name__ == '__main__':
    unittest.main()
