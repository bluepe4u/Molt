"""Exercise the signed smoke policy offline. Never start an installer or use a real identity."""
import hashlib
from pathlib import Path
import subprocess as sp
import tempfile
import unittest
from unittest.mock import patch

import signed_package as policy


class SignedCandidate(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.sums = self.root / 'SHA256SUMS'
        self.sums.write_bytes(b'synthetic expected files')
        self.approved = hashlib.sha256(self.sums.read_bytes()).hexdigest()
        self.pin = 'b' * 64
        self.run = self.enterContext(patch('subprocess.run', autospec=True))
        self.output = self.enterContext(patch('subprocess.check_output', autospec=True))

    def test_reject_development_even_with_approved_sums(self):
        for ext, signing in [('zip', 'ad-hoc'), ('deb', 'unsigned'), ('exe', 'unsigned')]:
            with self.assertRaises(ValueError):
                policy.candidate(self.root / f'molt.{ext}', signing, self.approved, self.pin)
        self.run.assert_not_called()
        self.output.assert_not_called()

    def test_rewritten_or_unpinned_sums_stop_before_execution(self):
        self.sums.write_bytes(b'replacement')
        for approved in ('', self.approved):
            with self.assertRaises(ValueError):
                policy.candidate(self.root / 'molt.exe', 'authenticode', approved, self.pin)
        self.output.assert_not_called()

    def test_mac_requires_developer_id_ticket_and_gatekeeper(self):
        app = self.root / 'Molt.app'
        with self.assertRaises(ValueError):
            policy.developer_id(app, '')
        self.run.assert_not_called()
        policy.developer_id(app, 'TESTTEAM01')
        self.assertEqual([c.args[0][0] for c in self.run.call_args_list], ['codesign', 'xcrun', 'spctl'])
        self.assertTrue(all(c.kwargs['check'] and c.args[0][-1] == app for c in self.run.call_args_list))
        self.assertIn('subject.OU] = "TESTTEAM01"', self.run.call_args_list[0].args[0][-2])
        for i in range(3):
            self.run.side_effect = [None] * i + [sp.CalledProcessError(1, 'verify')]
            with self.assertRaises(sp.CalledProcessError):
                policy.developer_id(app, 'TESTTEAM01')

    def test_windows_requires_trusted_certificate_and_valid_signature(self):
        exe = self.root / 'setup.exe'
        self.output.return_value = self.pin.upper() + '\n'
        policy.candidate(exe, 'authenticode', self.approved, self.pin)
        self.assertEqual(self.output.call_args.kwargs['env']['MOLT_QA_PE'], str(exe))
        with self.assertRaises(ValueError):
            policy.authenticode(self.root / 'molt.exe', 'a' * 64)
        self.output.side_effect = sp.CalledProcessError(1, 'powershell')
        with self.assertRaises(sp.CalledProcessError):
            policy.candidate(exe, 'authenticode', self.approved, self.pin)

    def test_debian_requires_pinned_keyring_and_signature_on_exact_sums(self):
        deb = self.root / 'molt.deb'
        key = self.root / 'publisher.gpg'
        key.write_bytes(b'fixture keyring')
        with self.assertRaises(ValueError):
            policy.candidate(deb, 'openpgp', self.approved, self.pin)
        self.run.assert_not_called()
        pin = hashlib.sha256(key.read_bytes()).hexdigest()
        policy.candidate(deb, 'openpgp', self.approved, pin)
        args = self.run.call_args.args[0]
        self.assertEqual(args[0], 'gpgv')
        self.assertEqual(args[-4:], ['--keyring', key, self.root / 'SHA256SUMS.sig', self.sums])
        self.assertTrue(self.run.call_args.kwargs['check'])
        self.run.side_effect = sp.CalledProcessError(1, 'gpgv')
        with self.assertRaises(sp.CalledProcessError):
            policy.candidate(deb, 'openpgp', self.approved, pin)


if __name__ == '__main__':
    unittest.main()
