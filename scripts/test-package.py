"""Exercise CI packages on a separate ephemeral host, without a Rust build."""
import argparse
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

import signed_package


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def verify(folder):
    name, target = {
        'Darwin': ('zip', 'aarch64-apple-darwin' if platform.machine() == 'arm64' else 'x86_64-apple-darwin'),
        'Linux': ('deb', 'x86_64-unknown-linux-gnu'),
        'Windows': ('exe', 'x86_64-pc-windows-msvc'),
    }[platform.system()]
    manifest, = folder.rglob('build.json')
    folder = manifest.parent
    package, = folder.glob('*.' + name)
    metadata = folder / 'build.json'
    expected = ''.join(f'{digest(p)}  {p.name}\n' for p in (package, metadata))
    check((folder / 'SHA256SUMS').read_bytes() == expected.encode(), 'bad checksums')
    info = json.loads(metadata.read_text())
    version = tomllib.loads(Path('Cargo.toml').read_text())['package']['version']
    check(info['dirty'] is False and info['commit'] == os.environ['GITHUB_SHA'], 'wrong source')
    check(info['lock_sha256'] == digest(Path('Cargo.lock')), 'wrong dependency lock')
    check(info['version'] == version and info['package'] == package.name, 'wrong package')
    check(info['target'] == target and package.name == f'molt-v{version}-{target}.{name}', 'wrong target or version')
    return package, info


def desktop_smoke(binary):
    """Launch the installed payload, never the build checkout or a real project."""
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp).resolve()
        project = home / 'Offline Project'
        project.mkdir()
        env = dict(os.environ, HOME=str(home), USERPROFILE=str(home), CFFIXED_USER_HOME=str(home),
                   MOLT_REDUCED_MOTION='1')
        client = sp.Popen([binary], cwd=project, env=env)
        try:
            if sys.platform == 'darwin':
                tool = ['xcrun', 'swift', 'scripts/fixtures/window-macos.swift']
            else:
                tool = ['powershell.exe', '-NoProfile', '-NonInteractive', '-File',
                        'scripts/fixtures/window-windows.ps1']
            sp.run([*tool, str(client.pid)], check=True, timeout=90)
            check(client.wait(timeout=15) == 0, 'desktop did not close cleanly')
        finally:
            if client.poll() is None:
                client.kill()
                client.wait(timeout=5)
        saved = json.loads((home / '.molt/sessions.json').read_bytes())
        chat, = saved['data']['chats']
        check(saved['schema'] == 1 and not chat['draft'] and not chat['session']['history'],
              'unexpected first-run state')
        check(chat['session']['cwd'] == '' and chat['session']['policy'] == 'ChatOnly',
              'launch selected a folder without permission')
        check(not any(project.iterdir()), 'fresh project modified')
        print('PASS: installed desktop window, fresh profile and normal close')


def exercise(folder, tmp, *, signed=False):
    package, info = verify(folder)
    if signed:
        publisher = os.environ['MOLT_QA_PUBLISHER']
        signed_package.candidate(package, info['signing'], os.environ['MOLT_QA_SUMS'], publisher)
        print('Approved candidate:', info['commit'], package.name, digest(package), flush=True)
    else:
        check(info['signing'] == ('ad-hoc' if sys.platform == 'darwin' else 'unsigned'),
              'unexpected development signing metadata')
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
            if signed:
                signed_package.developer_id(app, publisher)
            else:
                sp.run(['codesign', '--verify', '--deep', '--strict', app], check=True)
            with (app / 'Contents/Info.plist').open('rb') as plist:
                check(plistlib.load(plist)['CFBundleIconFile'] == 'Molt.icns', 'wrong app icon')
            check(digest(docs / 'Molt.icns') == digest(Path('assets/icons/Molt.icns')), 'wrong Mac icon')
        elif sys.platform == 'win32':
            if signed:
                signed_package.authenticode(binary, publisher)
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
        for file in ['LICENSE', 'docs/install.md', 'assets/OFL.txt',
                     'assets/ebgaramond-OFL.txt', 'assets/playball-OFL.txt',
                     'assets/zen-OFL.txt', 'assets/notoemoji-OFL.txt',
                     'assets/notosymbols-OFL.txt']:
            check(digest(docs / Path(file).name) == digest(Path(file)), 'missing or altered notice')
        third_party = Path('assets/THIRD-PARTY-NOTICES.txt')
        check((docs / third_party.name).read_bytes() == third_party.read_bytes().replace(b'\r\n', b'\n'),
              'missing or altered third-party notices')
        version = sp.check_output([binary, '--version'], timeout=10, text=True).strip()
        if sys.platform != 'win32':
            check(version == 'Molt ' + info['version'], 'wrong desktop version')
        check(marker.read_text() == 'preserve me', 'profile lost during install')
    if sys.platform.startswith('linux'):
        probe = ['/usr/bin/python3', 'scripts/smoke-x11.py', binary]
        if signed:
            probe = ['dbus-run-session', '--', *probe, '--atspi']
        sp.run(['xvfb-run', '-a', '-s', '-screen 0 1600x1000x24', 'bash', '-c',
                'openbox & sleep 1; exec "$@"', 'smoke', *probe], check=True, timeout=75)
    elif sys.platform == 'darwin' or signed:
        desktop_smoke(binary)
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
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--signed', action='store_true', help='require publisher verification before execution')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        exercise(Path('artifacts').resolve(), Path(temp), signed=args.signed)
