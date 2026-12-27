#!/usr/bin/env python3
"""Rehearse the 0.7 → 0.8 profile upgrade and rollback on Linux.

Fetch origin/main first. With no arguments, build both commits in a temporary
directory. To reuse trusted binaries, pass OLD NEW, each beside its own
build.json (version, commit, dirty, lock_sha256 and executable_sha256 as in
scripts/package.py). Neither version embeds its Git revision. The manifest
binds a local build record to its bytes, it cannot authenticate the builder.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess as sp
import tarfile
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
OLD = '6a0186a5806d2360d802e4a1b87a9b0d77ee496a'


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def git(*args):
    return sp.check_output(['git', *args], cwd=ROOT)


def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def program(tmp, revision, version, supplied):
    manifest = tomllib.loads(git('show', f'{revision}:Cargo.toml').decode())
    require(manifest['package']['version'] == version, f'Expected {version} at {revision}')
    print(f'Molt {version}  {revision}', flush=True)
    if supplied:
        binary = supplied.resolve(strict=True)
        record = json.loads(binary.with_name('build.json').read_bytes())
        require(record['version'] == version and record['commit'] == revision
                and record['dirty'] is False
                and record['lock_sha256'] == hashlib.sha256(git('show', f'{revision}:Cargo.lock')).hexdigest()
                and record['executable_sha256'] == digest(binary),
                f'{binary} does not match a clean build of {revision}')
        return binary

    source = tmp / version
    source.mkdir()
    with tempfile.TemporaryFile(dir=tmp) as archive:
        sp.run(['git', 'archive', revision], cwd=ROOT, stdout=archive, check=True)
        archive.seek(0)
        with tarfile.open(fileobj=archive) as tree:
            tree.extractall(source, filter='data')
    # Share dependency builds, but keep each executable before Cargo replaces it.
    target = tmp / 'target'
    sp.run(['cargo', 'build', '--locked', '--target-dir', target, '--config',
            'profile.dev.debug=0'], cwd=source, check=True)
    return (target / 'debug/molt').rename(source / 'molt')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('old', type=Path, nargs='?')
    parser.add_argument('new', type=Path, nargs='?')
    args = parser.parse_args()
    if bool(args.old) != bool(args.new):
        parser.error('supply both programs or neither')
    current = git('rev-parse', 'origin/main^{commit}').decode().strip()
    with tempfile.TemporaryDirectory(prefix='molt-upgrade-') as directory:
        tmp = Path(directory)
        program(tmp, OLD, '0.7.0', args.old)
        program(tmp, current, '0.8.0', args.new)


if __name__ == '__main__':
    main()
