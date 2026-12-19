"""Publisher checks for staged release candidates. Never sign or import private keys."""
import hashlib
import os
import re
import subprocess as sp
import tempfile


def require_hex(value, label):
    if not re.fullmatch('[a-fA-F0-9]{64}', value):
        raise ValueError(f'Missing or invalid {label} SHA-256 pin')
    return value.lower()


def pinned(path, expected):
    with path.open('rb') as stream:
        actual = hashlib.file_digest(stream, 'sha256').hexdigest()
    if actual != require_hex(expected, path.name):
        raise ValueError(f'Unapproved {path.name}')


def authenticode(path, publisher):
    # Both the installer and installed PE must have the approved leaf certificate.
    pin = require_hex(publisher, 'publisher certificate')
    output = sp.check_output(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', '''
        $ErrorActionPreference = 'Stop'
        $s = Get-AuthenticodeSignature -LiteralPath $env:MOLT_QA_PE
        if ($s.Status -ne 'Valid' -or $s.SignatureType -ne 'Authenticode' -or
            !$s.SignerCertificate -or !$s.TimeStamperCertificate) { throw 'Invalid Authenticode signature' }
        $hash = [Security.Cryptography.SHA256]::Create().ComputeHash($s.SignerCertificate.RawData)
        [BitConverter]::ToString($hash).Replace('-', '')
    '''], env=dict(os.environ, MOLT_QA_PE=str(path)), text=True, timeout=90)
    if output.strip().lower() != pin:
        raise ValueError('Unexpected Windows publisher')


def developer_id(app, team):
    if not re.fullmatch('[A-Z0-9]{10}', team):
        raise ValueError('Missing or invalid Apple Team ID')
    requirement = ('identifier "com.github.bluepe4u.molt" and anchor apple generic '
                   'and certificate leaf[field.1.2.840.113635.100.6.1.13] exists '
                   f'and certificate leaf[subject.OU] = "{team}"')
    sp.run(['codesign', '--verify', '--deep', '--strict', '-R=' + requirement, app], check=True)
    sp.run(['xcrun', 'stapler', 'validate', app], check=True)
    sp.run(['spctl', '--assess', '--type', 'execute', '--verbose=4', app], check=True)


def candidate(package, signing, approved_sums, publisher):
    """Called after exact package + manifest hash checks, before any installer."""
    sums = package.with_name('SHA256SUMS')
    pinned(sums, approved_sums)
    expected = {'.zip': 'developer-id', '.exe': 'authenticode', '.deb': 'openpgp'}
    if signing != expected[package.suffix]:
        raise ValueError('Expected publisher-signed build metadata')
    if package.suffix == '.exe':
        authenticode(package, publisher)
    elif package.suffix == '.deb':
        # Export of the release public key only, pinned independently of the download.
        keyring = sums.with_name('publisher.gpg').resolve()
        pinned(keyring, publisher)
        with tempfile.TemporaryDirectory() as home:
            sp.run(['gpgv', '--homedir', home, '--keyring', keyring,
                    sums.with_name('SHA256SUMS.sig'), sums], check=True)
    # On macOS the .app (not its zip container) carries the signature. Check
    # each extraction with developer_id before executing even --version.
