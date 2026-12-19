"""Test native AppKit review semantics on macOS without controlling another app."""
from pathlib import Path
import os
import shutil
import subprocess as sp
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / 'scripts/fixtures'


def main():
    if sys.platform != 'darwin':
        raise SystemExit('Requires an interactive macOS desktop with Command Line Tools')
    with tempfile.TemporaryDirectory() as temp:
        base = Path(temp).resolve()
        for folder in ['src', 'assets', 'examples']:
            shutil.copytree(ROOT / folder, base / folder)
        for file in ['Cargo.toml', 'Cargo.lock', 'build.rs']:
            shutil.copyfile(ROOT / file, base / file)
        main_rs = base / 'src/main.rs'
        source = main_rs.read_text()
        if source.count('Box::new(Molt::new(') != 1:
            raise RuntimeError('Unexpected desktop construction site')
        main_rs.write_text(source.replace('Box::new(Molt::new(', 'Box::new(Probe::new(')
                           + '\n' + (FIXTURES / 'access-macos.rs').read_text())
        sp.run(['xcrun', 'clang', '-fobjc-arc', '-c',
                FIXTURES / 'access-macos.m', '-o', base / 'probe.o'], check=True)
        target = ROOT / 'target/access-macos'
        sp.run(['cargo', 'rustc', '--locked', '--offline', '--bin', 'molt', '--target-dir', target,
                '--', f'-Clink-arg={base}/probe.o'], cwd=base, check=True)
        home, project = base / 'home', base / 'Offline Project'
        home.mkdir()
        project.mkdir()
        env = dict(HOME=str(home), CFFIXED_USER_HOME=str(home), PATH='/usr/bin:/bin',
                   MOLT_REDUCED_MOTION='1', TMPDIR=temp)
        result = sp.run([target / 'debug/molt', project], cwd=project, env=env,
                        timeout=20, check=True, stdout=sp.PIPE, text=True)
        if 'PASS AppKit' not in result.stdout or any(project.iterdir()):
            raise RuntimeError('Expected native denial and an untouched project')
        print('PASS AppKit literal review and native Deny action')


if __name__ == '__main__':
    main()
