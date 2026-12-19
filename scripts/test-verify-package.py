"""Offline verification-policy tests. Never use a GitHub session or a real package."""
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest
from unittest.mock import patch

verify = runpy.run_path(str(Path(__file__).with_name('verify-package.py')))['verify']


class Verification(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.package = self.folder / 'molt-v0.8.0-aarch64-apple-darwin.zip'
        self.package.write_bytes(b'synthetic archive')
        self.metadata = self.folder / 'build.json'
        self.sums = self.folder / 'SHA256SUMS'
        self.commit = 'a' * 40
        self.info = dict(package=self.package.name, commit=self.commit, dirty=False)
        self.refresh()
        stub = patch('subprocess.run', autospec=True)
        self.addCleanup(stub.stop)
        self.run_gh = stub.start()

    def refresh(self):
        self.metadata.write_text(json.dumps(self.info))
        self.sums.write_bytes(''.join(f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n'
                                     for p in (self.package, self.metadata)).encode())

    def test_three_subjects_same_trusted_identity(self):
        verify(self.package, self.commit)
        for path in (self.package, self.metadata, self.sums):
            self.run_gh.assert_any_call([
                'gh', 'attestation', 'verify', str(path), '--repo', 'bluepe4u/Molt',
                '--deny-self-hosted-runners', '--signer-workflow', 'bluepe4u/Molt/.github/workflows/ci.yml',
                '--source-ref', 'refs/heads/main', '--source-digest', self.commit,
            ], check=True)
        self.assertEqual(self.run_gh.call_count, 3)

    def test_corrupt_package_and_untrusted_paths(self):
        self.package.write_bytes(b'changed')
        with self.assertRaises(ValueError):
            verify(self.package, self.commit)
        self.refresh()
        self.sums.write_bytes(self.sums.read_bytes() + b'0' * 64 + b'  ../other\n')
        with self.assertRaises(ValueError):
            verify(self.package, self.commit)
        self.run_gh.assert_not_called()

    def test_refuse_wrong_source_even_with_matching_checksums(self):
        for commit in ('main', 'b' * 40):
            with self.assertRaises(ValueError):
                verify(self.package, commit)
        self.info['dirty'] = True
        self.refresh()
        with self.assertRaises(ValueError):
            verify(self.package, self.commit)
        self.run_gh.assert_not_called()

    def test_rewritten_files_still_require_every_attestation(self):
        self.package.write_bytes(b'replacement')
        self.refresh()
        for until in range(3):
            self.run_gh.side_effect = [None] * until + [subprocess.CalledProcessError(1, 'gh')]
            with self.assertRaises(subprocess.CalledProcessError):
                verify(self.package, self.commit)


if __name__ == '__main__':
    unittest.main()
