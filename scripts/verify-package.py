"""Check a downloaded main-branch Molt development package without installing it."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess


REPOSITORY = 'bluepe4u/Molt'


def verify(package, commit):
    if not re.fullmatch('[0-9a-f]{40}', commit):
        raise ValueError('Supply the expected full Git commit from a trusted source')
    metadata = package.with_name('build.json')
    checksums = package.with_name('SHA256SUMS')
    files = (package, metadata, checksums)
    if any(not path.is_file() or path.is_symlink() for path in files):
        raise ValueError('Expected the package, build.json and SHA256SUMS as regular files')
    # Never let a downloaded checksum list select files or command-line arguments.
    expected = ''
    for path in (package, metadata):
        with path.open('rb') as f:
            expected += f'{hashlib.file_digest(f, "sha256").hexdigest()}  {path.name}\n'
    if checksums.read_bytes() != expected.encode():
        raise ValueError('Checksum mismatch or unexpected file list')
    info = json.loads(metadata.read_bytes())
    if not isinstance(info, dict) or info.get('dirty') is not False or (
            info.get('commit') != commit or info.get('package') != package.name):
        raise ValueError('Package is not a clean build of the expected revision')
    for path in files:
        subprocess.run([
            'gh', 'attestation', 'verify', str(path.absolute()), '--repo', REPOSITORY,
            '--deny-self-hosted-runners', '--signer-workflow', f'{REPOSITORY}/.github/workflows/ci.yml',
            '--source-ref', 'refs/heads/main', '--source-digest', commit,
        ], check=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=Path, help='inner .zip, .exe or .deb, not the Actions wrapper')
    parser.add_argument('commit', help='trusted 40-character commit on main, not read from the download')
    args = parser.parse_args()
    try:
        verify(args.package, args.commit)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f'Not verified: {exc}\n')
    print('Verified GitHub build provenance and checksums. This is not publisher code signing.')
