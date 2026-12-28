"""Build one local development package from the matching locked release build."""
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess as sp
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
TARGETS = {
    'aarch64-apple-darwin': 'zip',
    'x86_64-apple-darwin': 'zip',
    'x86_64-unknown-linux-gnu': 'deb',
    'x86_64-pc-windows-msvc': 'exe',
}


def output(*args):
    return sp.check_output(args, cwd=ROOT, text=True).strip()


def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def notices(dest):
    result = sp.run([sys.executable, ROOT / 'scripts/notices.py', '--check'], cwd=ROOT)
    if result.returncode:
        raise SystemExit(result.returncode)
    dest.mkdir(parents=True, exist_ok=True)
    for item in ['LICENSE', 'docs/install.md', 'assets/OFL.txt',
                 'assets/ebgaramond-OFL.txt', 'assets/playball-OFL.txt',
                 'assets/zen-OFL.txt', 'assets/notoemoji-OFL.txt',
                 'assets/notosymbols-OFL.txt']:
        shutil.copyfile(ROOT / item, dest / Path(item).name)
    # A Windows checkout can have CRLF. Ship the same LF bytes on all targets.
    third_party = ROOT / 'assets/THIRD-PARTY-NOTICES.txt'
    (dest / third_party.name).write_bytes(third_party.read_bytes().replace(b'\r\n', b'\n'))


def mac(stage, binary, version, package):
    app = stage / 'Molt.app'
    contents = app / 'Contents'
    (contents / 'MacOS').mkdir(parents=True)
    shutil.copy2(binary, contents / 'MacOS/molt')
    notices(contents / 'Resources')
    shutil.copyfile(ROOT / 'assets/icons/Molt.icns', contents / 'Resources/Molt.icns')
    info = dict(CFBundleIconFile='Molt.icns', CFBundleExecutable='molt', CFBundleName='Molt', CFBundleDisplayName='Molt',
                CFBundleIdentifier='com.github.bluepe4u.molt', CFBundlePackageType='APPL',
                CFBundleShortVersionString=version, CFBundleVersion=version,
                NSHighResolutionCapable=True, LSApplicationCategoryType='public.app-category.developer-tools')
    (contents / 'Info.plist').write_bytes(plistlib.dumps(info))
    sp.run(['codesign', '--force', '--sign', '-', app], check=True)
    sp.run(['codesign', '--verify', '--strict', '--deep', app], check=True)
    sp.run(['ditto', '-c', '-k', '--keepParent', app, package], check=True)
    return contents / 'MacOS/molt'


def linux(stage, binary, version, package):
    root = stage / 'payload'
    exe = root / 'usr/bin/molt'
    exe.parent.mkdir(parents=True)
    shutil.copy2(binary, exe)
    notices(root / 'usr/share/doc/molt-desktop')
    for icon in (ROOT / 'assets/icons').glob('*.png'):
        dest = root / 'usr/share/icons/hicolor' / f'{icon.stem}x{icon.stem}' / 'apps'
        dest.mkdir(parents=True)
        shutil.copyfile(icon, dest / 'molt.png')
    entry = root / 'usr/share/applications/molt.desktop'
    entry.parent.mkdir(parents=True)
    entry.write_text('''[Desktop Entry]
Type=Application
Name=Molt
Icon=molt
StartupWMClass=molt
Keywords=Git;Coding;Assistant;
Comment=Chat or work on a project in Molt
Exec=/usr/bin/molt
Terminal=false
Categories=Development;
''')
    (root / 'DEBIAN').mkdir()
    (root / 'DEBIAN/control').write_text(f'''Package: molt-desktop
Version: {version}
Architecture: amd64
Maintainer: Molt contributors <bluepe4u@users.noreply.github.com>
Section: devel
Priority: optional
Depends: bash, libc6, libgcc-s1, libgl1, libx11-6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0
Recommends: git, curl, xdg-desktop-portal, xdg-utils
Description: Molt native one-shell desktop harness
''')
    sp.run(['dpkg-deb', '--root-owner-group', '--build', root, package], check=True)
    return exe


def windows(stage, binary, version, package):
    payload = stage / 'payload'
    notices(payload / 'docs')
    shutil.copyfile(binary, payload / 'molt.exe')
    shutil.copyfile(ROOT / 'assets/icons/Molt.ico', stage / 'Molt.ico')
    shutil.copyfile(ROOT / 'scripts/windows.iss', stage / 'windows.iss')
    compiler = shutil.which('iscc') or Path(os.environ['ProgramFiles(x86)']) / 'Inno Setup 6/ISCC.exe'
    sp.run([compiler, '/Q', f'/DVersion={version}', 'windows.iss'], cwd=stage, check=True)
    shutil.move(stage / 'setup.exe', package)
    return payload / 'molt.exe'


def measure_previous_size(stage, version, extension):
    """One-off #71 comparison on native runners. Discard the copy before upload."""
    with tempfile.TemporaryDirectory() as temp:
        scratch = Path(temp)
        copy = scratch / 'compare'
        shutil.copytree(stage, copy, ignore=shutil.ignore_patterns('THIRD-PARTY-NOTICES.txt', 'molt-v*'))
        if extension == 'zip':
            app = copy / 'Molt.app'
            sp.run(['codesign', '--force', '--sign', '-', app], check=True)
            sp.run(['codesign', '--verify', '--strict', '--deep', app], check=True)
            previous = scratch / 'baseline.zip'
            sp.run(['ditto', '-c', '-k', '--keepParent', app, previous], check=True)
        elif extension == 'exe':
            compiler = shutil.which('iscc') or Path(os.environ['ProgramFiles(x86)']) / 'Inno Setup 6/ISCC.exe'
            sp.run([compiler, '/Q', f'/DVersion={version}', 'windows.iss'], cwd=copy, check=True)
            previous = copy / 'setup.exe'
        else:
            previous = scratch / 'baseline.deb'
            sp.run(['dpkg-deb', '--root-owner-group', '--build', copy / 'payload', previous], check=True)
        print(f'Before third-party notices: {previous.stat().st_size} bytes')


def main():
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['package']['version']
    rust = output('rustc', '-vV')
    target = next(line[6:] for line in rust.splitlines() if line.startswith('host: '))
    extension = TARGETS[target]
    metadata = json.loads(output('cargo', 'metadata', '--locked', '--format-version=1', '--no-deps'))
    sp.run(['cargo', 'build', '--release', '--locked', '--bin', 'molt'], cwd=ROOT, check=True)
    binary = Path(metadata['target_directory']) / 'release' / ('molt.exe' if extension == 'exe' else 'molt')
    dest = ROOT / 'dist' / target
    dest.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temp:
        stage = Path(temp)
        package = stage / f'molt-v{version}-{target}.{extension}'
        executable = {'zip': mac, 'deb': linux, 'exe': windows}[extension](stage, binary, version, package)
        measure_previous_size(stage, version, extension)
        manifest = dict(version=version, target=target, commit=output('git', 'rev-parse', 'HEAD'),
                        dirty=bool(output('git', 'status', '--porcelain')), rustc=rust,
                        cargo=output('cargo', '--version'), lock_sha256=digest(ROOT / 'Cargo.lock'),
                        executable_sha256=digest(executable), package=package.name,
                        signing='ad-hoc' if extension == 'zip' else 'unsigned')
        info = stage / 'build.json'
        info.write_text(json.dumps(manifest, indent=2) + '\n', encoding='utf-8')
        hashes = stage / 'SHA256SUMS'
        hashes.write_text(''.join(f'{digest(f)}  {f.name}\n' for f in (package, info)), newline='\n')
        for item in (package, info, hashes):
            shutil.copyfile(item, dest / item.name)
        print(f'Package size: {package.stat().st_size} bytes')
        print(dest / package.name)


if __name__ == '__main__':
    main()
