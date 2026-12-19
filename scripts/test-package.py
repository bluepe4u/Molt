"""Exercise CI packages on a separate ephemeral host, without a Rust build."""
import hashlib
import json
import os
import plistlib
from pathlib import Path
import platform
import shutil
import subprocess as sp
import sys
import tempfile
import tomllib


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def verify(folder):
    name = {'Darwin': 'zip', 'Linux': 'deb', 'Windows': 'exe'}[platform.system()]
    manifest, = folder.rglob('build.json')
    folder = manifest.parent
    package, = folder.glob('*.' + name)
    metadata = folder / 'build.json'
    expected = ''.join(f'{digest(p)}  {p.name}\n' for p in (package, metadata))
    check((folder / 'SHA256SUMS').read_text() == expected, 'bad checksums')
    info = json.loads(metadata.read_text())
    version = tomllib.loads(Path('Cargo.toml').read_text())['package']['version']
    check(not info['dirty'] and info['commit'] == os.environ['GITHUB_SHA'], 'wrong source')
    check(info['lock_sha256'] == digest(Path('Cargo.lock')), 'wrong dependency lock')
    check(info['version'] == version and info['package'] == package.name, 'wrong package')
    check(package.name == f"molt-v{version}-{info['target']}.{name}", 'wrong version')
    return package, info


def exercise(folder, tmp):
    package, info = verify(folder)
    if sys.platform == 'darwin':
        app = tmp / 'Molt.app'
        binary = app / 'Contents/MacOS/molt'
        docs = app / 'Contents/Resources'
        install = ['ditto', '-x', '-k', package, tmp]
    elif sys.platform == 'win32':
        app = tmp / 'Molt'
        binary = app / 'molt.exe'
        docs = app / 'docs'
        install = [package, '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', f'/DIR={app}']
    else:
        binary = Path('/usr/bin/molt')
        docs = Path('/usr/share/doc/molt-desktop')
        install = ['sudo', 'apt-get', 'install', '-y', '--reinstall', str(package)]
    check(not binary.exists(), 'already installed')
    profile = Path.home() / '.molt'
    profile.mkdir(exist_ok=True)
    marker = profile / 'qa-preserve'
    with marker.open('x') as f:
        f.write('preserve me')
    for _ in range(2):
        sp.run(install, check=True)
        if sys.platform == 'darwin':
            sp.run(['codesign', '--verify', '--deep', '--strict', app], check=True)
            with (app / 'Contents/Info.plist').open('rb') as plist:
                check(plistlib.load(plist)['CFBundleIconFile'] == 'Molt.icns', 'wrong app icon')
            check(digest(docs / 'Molt.icns') == digest(Path('assets/icons/Molt.icns')), 'wrong Mac icon')
        elif sys.platform == 'win32':
            # Confirm Explorer can locate the icon group in the installed PE.
            import ctypes
            count = ctypes.windll.shell32.ExtractIconExW(str(binary), -1, None, None, 0)
            check(count > 0, 'missing desktop icon resource')
        else:
            entry = Path('/usr/share/applications/molt.desktop').read_text().splitlines()
            check('Icon=molt' in entry and 'StartupWMClass=molt' in entry, 'wrong launcher')
            for icon in Path('assets/icons').glob('*.png'):
                installed = Path(f'/usr/share/icons/hicolor/{icon.stem}x{icon.stem}/apps/molt.png')
                check(digest(icon) == digest(installed), 'wrong theme icon')
        check(digest(binary) == info['executable_sha256'], 'wrong executable')
        for file in ['LICENSE', 'docs/install.md', 'assets/OFL.txt', 'assets/ebgaramond-OFL.txt', 'assets/playball-OFL.txt']:
            check(digest(docs / Path(file).name) == digest(Path(file)), 'missing or altered notice')
        version = sp.check_output([binary, '--version'], timeout=10, text=True).strip()
        if sys.platform != 'win32':
            check(version == 'Molt ' + info['version'], 'wrong desktop version')
        check(marker.read_text() == 'preserve me', 'profile lost during install')
    if sys.platform.startswith('linux'):
        sp.run(['xvfb-run', '-a', '-s', '-screen 0 1600x1000x24', 'bash', '-c',
                'openbox & sleep 1; python3 scripts/smoke-x11.py /usr/bin/molt'],
               check=True, timeout=60)
    if sys.platform == 'darwin':
        shutil.rmtree(app)
    elif sys.platform == 'win32':
        sp.run([app / 'unins000.exe', '/VERYSILENT', '/NORESTART'], check=True)
    else:
        sp.run(['sudo', 'apt-get', 'remove', '-y', 'molt-desktop'], check=True)
    check(not binary.exists() and marker.read_text() == 'preserve me', 'uninstall failed')
    marker.unlink()
    print('PASS: install, reinstall, installed binary, notices, removal and profile marker')


if __name__ == '__main__':
    check(os.getenv('RUNNER_ENVIRONMENT') == 'github-hosted' and os.getenv('GITHUB_ACTIONS') == 'true',
          'Install tests require a disposable hosted runner')
    with tempfile.TemporaryDirectory() as temp:
        exercise(Path('artifacts').resolve(), Path(temp))
