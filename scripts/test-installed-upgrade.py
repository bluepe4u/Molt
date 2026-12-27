#!/usr/bin/env python3
"""Exercise installed 0.7 -> 0.8 and rollback on disposable GitHub runners.

0.7 had no installer. Its real program is packaged here with today's recipe.
Only the windows, saves, installs and removals are live. All chats, including
interrupted turns, are synthetic. No provider or command should run.
"""
from contextlib import contextmanager
import copy
from dataclasses import dataclass
import importlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess as sp
import sys
import tarfile
import tempfile
import threading
import time
import tomllib

import package

upgrade = importlib.import_module('test-upgrade')
require = upgrade.require
tree = upgrade.tree
WINDOWS = sys.platform == 'win32'
EXE = Path('molt.exe' if WINDOWS else 'Contents/MacOS/molt')
SILENT = ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART']


@dataclass
class Build:
    version: str
    installer: Path
    executable_sha256: str


def builds(tmp):
    print("0.7 never shipped an installer. Packaging the original program with today's recipe.")
    source = tmp / 'source'
    source.mkdir()
    with tempfile.TemporaryFile(dir=tmp) as archive:
        sp.run(['git', 'archive', upgrade.OLD], cwd=package.ROOT, stdout=archive, check=True)
        archive.seek(0)
        with tarfile.open(fileobj=archive) as files:
            files.extractall(source, filter='data')
    version = tomllib.loads((source / 'Cargo.toml').read_text())['package']['version']
    require(version == '0.7.0', 'Wrong historical version')
    # Share dependency builds. Package the old binary before Cargo replaces it.
    target = package.ROOT / 'target'
    sp.run(['cargo', 'build', '--release', '--locked', '--bin', 'molt', '--target-dir', target],
           cwd=source, check=True)
    stage = tmp / 'stage'
    stage.mkdir()
    installer = tmp / ('old.exe' if WINDOWS else 'old.zip')
    pack = package.windows if WINDOWS else package.mac
    binary = pack(stage, target / 'release' / EXE.name, version, installer)
    old = Build(version, installer, package.digest(binary))
    print(f'0.7.0 (reconstructed) {upgrade.OLD} package SHA-256 {package.digest(installer)}')

    package.main()
    manifest, = (package.ROOT / 'dist').glob('*/build.json')
    info = json.loads(manifest.read_bytes())
    require(info['version'] == '0.8.0' and info['dirty'] is False
            and info['commit'] == package.output('git', 'rev-parse', 'HEAD')
            and info['lock_sha256'] == package.digest(package.ROOT / 'Cargo.lock'),
            'Wrong 0.8 source or lockfile')
    new = Build(info['version'], manifest.parent / info['package'], info['executable_sha256'])
    sums = ''.join(f'{package.digest(p)}  {p.name}\n' for p in (new.installer, manifest))
    require((manifest.parent / 'SHA256SUMS').read_bytes() == sums.encode(), 'Wrong checksums')
    require(new.executable_sha256 != old.executable_sha256, 'Builds have the same executable')
    print(f"0.8.0 {info['commit']} package SHA-256 {package.digest(new.installer)}")
    return old, new


def powershell(script, **env):
    sp.run(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command',
            "$ErrorActionPreference = 'Stop'\n" + script],
           env=dict(os.environ, **env), check=True, timeout=45)


def windows_entries(app, version=''):
    # Count per-user and machine registrations, including a stale 32-bit installation.
    powershell(r"""
    $keys = @(
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
        'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
        'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
    )
    # A fresh user may have neither an Uninstall key nor a Programs folder.
    $apps = @($keys | Where-Object { Test-Path -LiteralPath $_ } | ForEach-Object {
        Get-ItemProperty -Path "$_\*"
    } | Where-Object {
        $_.DisplayName -match '^Molt(\s|$)' -or $_.PSChildName -eq 'bluepe4u.Molt_is1'
    })
    $shell = New-Object -ComObject WScript.Shell
    $menus = 'Programs', 'CommonPrograms' | ForEach-Object {
        [Environment]::GetFolderPath($_, 'DoNotVerify')
    }
    $links = @($menus | Where-Object { Test-Path -LiteralPath $_ } | ForEach-Object {
        Get-ChildItem -LiteralPath $_ -Recurse -File -Filter '*.lnk'
    } | ForEach-Object {
        $target = $shell.CreateShortcut($_.FullName).TargetPath
        if ($_.BaseName -match '^Molt(\s|$)' -or $target -like '*\molt.exe') { $_ }
    })
    $count = [int][bool]$env:MOLT_VERSION
    if ($apps.Count -ne $count -or $links.Count -ne $count) {
        $apps | Format-List DisplayName, DisplayVersion, InstallLocation
        $links | Format-List FullName
        throw "Expected $count Molt registration(s) and shortcut(s), found $($apps.Count) and $($links.Count)"
    }
    if ($count -and ($apps[0].DisplayVersion -ne $env:MOLT_VERSION -or
                     $apps[0].InstallLocation.TrimEnd('\') -ne $env:MOLT_APP -or
                     $shell.CreateShortcut($links[0].FullName).TargetPath -ne "$env:MOLT_APP\molt.exe")) {
        $apps | Format-List DisplayName, DisplayVersion, InstallLocation
        Write-Host ($shell.CreateShortcut($links[0].FullName).TargetPath)
        throw 'Wrong Installed apps version, folder or Start menu target'
    }
    """, MOLT_APP=str(app), MOLT_VERSION=version)


def check_program(binary, build):
    require(package.digest(binary) == build.executable_sha256, 'Wrong installed executable')


def payload(folder):
    return {p.relative_to(folder): package.digest(p) for p in folder.rglob('*') if p.is_file()}


def install(app, build):
    print(f'Installing {build.version} in {app}')
    with tempfile.TemporaryDirectory(dir=app.parent) as temp:
        stage = Path(temp)
        if WINDOWS:
            # The only Windows payload besides the program is the current recipe's notices.
            package.notices(stage / 'docs')
            expected = payload(stage) | {EXE: build.executable_sha256}
            sp.run([build.installer, *SILENT], check=True, timeout=120)
            windows_entries(app, build.version)
        else:
            sp.run(['ditto', '-x', '-k', build.installer, stage], check=True)
            bundle = stage / 'Molt.app'
            expected = payload(bundle)
            # Replace the whole bundle, never overlay files from the zip on the old app.
            if app.exists():
                app.rename(stage / 'previous.app')
            bundle.rename(app)
            info = plistlib.loads((app / 'Contents/Info.plist').read_bytes())
            require(info['CFBundleVersion'] == info['CFBundleShortVersionString'] == build.version,
                    'Wrong bundle version')
            sp.run(['codesign', '--verify', '--deep', '--strict', app], check=True)
        check_program(app / EXE, build)
        actual = payload(app)
        if WINDOWS:
            # Inno generates these on the target rather than shipping them in the payload.
            for name in ('unins000.exe', 'unins000.dat'):
                del actual[Path(name)]
        require(actual == expected, f'Missing, changed or leftover files: {actual.items() ^ expected.items()}')
    print(f'PASS {build.version} installed identity, executable and file inventory')


def uninstall(app):
    if WINDOWS:
        sp.run([app / 'unins000.exe', *SILENT], check=True, timeout=120)
        upgrade.until('uninstaller cleanup', lambda: not app.exists())
        windows_entries(app)
    else:
        shutil.rmtree(app)
    require(not app.exists(), 'Installation still present')


@contextmanager
def window(app, project, env):
    # On the Windows VM only, supply software OpenGL beside the installed
    # program for the lifetime of the window. Never overwrite a package file.
    libraries = []
    try:
        if WINDOWS:
            mesa = package.ROOT / 'target/mesa'
            require((mesa / 'opengl32.dll').is_file(), 'Missing software OpenGL')
            for dll in mesa.glob('*.dll'):
                dest = app / dll.name
                require(not dest.exists(), f'Unexpected existing {dest.name}')
                shutil.copyfile(dll, dest)
                libraries.append(dest)
        client = sp.Popen([app / EXE], cwd=project, env=env)
        try:
            if WINDOWS:
                powershell("""
                $app = Get-Process -Id $env:MOLT_PID
                while (!$app.MainWindowHandle.ToInt64()) {
                    if ($app.HasExited) { throw 'Molt exited before opening its window' }
                    Start-Sleep -Milliseconds 200
                    $app.Refresh()
                }
                """, MOLT_PID=str(client.pid))
            yield client
            if WINDOWS and client.poll() is None:
                powershell("""
                $app = Get-Process -Id $env:MOLT_PID
                if (!$app.CloseMainWindow()) { throw 'Molt rejected window close' }
                """, MOLT_PID=str(client.pid))
            elif not WINDOWS:
                sp.run(['xcrun', 'swift', package.ROOT / 'scripts/fixtures/window-macos.swift',
                        str(client.pid)], check=True, timeout=90)
            require(client.wait(timeout=15) == 0, 'Molt did not exit cleanly')
        finally:
            if client.poll() is None:
                client.kill()
                client.wait(timeout=10)
    finally:
        for dll in libraries:
            dll.unlink()


def open_and_save(app, project, env, *, observe=1, while_open=None):
    path = Path(env['HOME']) / '.molt/sessions.json'
    # Holding a file open can prevent replacement on Windows. Compare file IDs
    # across the atomic save, including on a restart with identical JSON.
    original = path.stat()
    with window(app, project, env) as client:
        time.sleep(observe)
        require(client.poll() is None, 'Molt exited during startup')
        if while_open:
            while_open(client)
    require(not os.path.samestat(original, path.stat()), 'No fresh sessions.json save')
    return upgrade.read(path)


def prepare(project):
    data = upgrade.prepare(project, light=True)
    # Match the on-disk turns in test-upgrade.py. Proposals and grants are
    # never saved. Only the user message remains for an unanswered review.
    finished, waiting, running = data['chats'][:3]
    for chat, calls in ((finished, 2), (waiting, 1), (running, 1)):
        chat['session']['history'] = [dict(role='user', text=chat['draft'])]
        chat['session']['meter']['calls'] = calls
        chat['draft'] = ''
    finished['session']['history'].extend([
        dict(role='command', text='echo finished >> ../replayed'),
        dict(role='output', text='exit status: 0'),
        dict(role='assistant', text=upgrade.ANSWER),
    ])
    running['session']['history'].append(dict(role='command', text='echo running >> ../replayed'))
    data['active'] = 2
    return data


def check_saved(before, after):
    upgrade.check_upgrade(before, after)
    # The Linux check samples the live theme instead. Here compare the saved preference.
    require(after['prefs']['light'] == before['prefs']['light']
            and not after['prefs']['follow_system'], 'Theme preference changed')


def check_backup(folder, original):
    require(tree(folder) == original, 'Wrong backup restored')


def must_fail(name, check, *args):
    try:
        check(*args)
    except RuntimeError as error:
        print(f'PASS caught {name}: {error}')
    else:
        raise RuntimeError(f'Accepted {name}')


def negative_checks(tmp, before, after, new, backup, original):
    broken = copy.deepcopy(after)
    del broken['chats'][3]['draft']
    must_fail('missing draft', check_saved, before, broken)
    broken = copy.deepcopy(after)
    broken['chats'][4]['session']['policy'] = 'Ask'
    must_fail('old Plan opened in Manual', check_saved, before, broken)
    must_fail('0.7 program left in place', check_program, tmp / 'stale', new)
    wrong = tmp / 'wrong-backup'
    shutil.copytree(backup, wrong)
    (wrong / 'note.txt').write_text('a different profile\n')
    must_fail('wrong backup with identical sessions', check_backup, wrong, original)


@contextmanager
def temporary_home(tmp):
    home = tmp / 'home'
    profile = home / '.molt'
    profile.mkdir(parents=True)
    if not WINDOWS:
        yield home
        return

    # Overriding USERPROFILE for Inno also redirects LocalAppData and the Start
    # menu. Keep their real defaults and expose only our disposable data at
    # the runner's otherwise absent profile path, including during uninstall.
    link = Path.home() / '.molt'
    require(not os.path.lexists(link), 'Refusing an existing Molt profile')
    sp.run(['cmd.exe', '/d', '/c', 'mklink', '/J', link, profile], check=True, timeout=15)
    try:
        require(link.is_junction() and link.samefile(profile), 'Wrong profile junction')
        yield home
    finally:
        if link.is_junction():
            link.rmdir()


def trial(tmp, home, old, new, server):
    if WINDOWS:
        app = Path(os.environ['LOCALAPPDATA']) / 'Programs/Molt'
        windows_entries(app)
    else:
        app = Path.home() / 'Applications/Molt.app'
    require(not app.exists() and not app.is_symlink(), 'Already installed')
    app.parent.mkdir(parents=True, exist_ok=True)
    profile = home / '.molt'
    project = tmp / 'Offline Project'
    project.mkdir()
    (project / 'example.txt').write_text('unchanged\n')
    initial = tree(project), project.stat().st_mtime_ns
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home), CFFIXED_USER_HOME=str(home),
               MOLT_REDUCED_MOTION='1')
    install(app, old)
    shutil.copyfile(app / EXE, tmp / 'stale')
    seed = prepare(project)
    (profile / 'sessions.json').write_text(json.dumps(dict(schema=1, data=seed)), encoding='utf-8')
    (profile / 'note.txt').write_text('keep me too\n')
    before = open_and_save(app, project, env)
    upgrade.match(seed, before, '0.7')
    original = tree(profile)
    backup = tmp / 'backup'
    shutil.copytree(profile, backup)

    def quiet():
        if WINDOWS:
            require((Path.home() / '.molt').samefile(profile), 'Lost profile junction')
        require(server.calls == 0, f'Unexpected Ollama connections: {server.calls}')
        require(not (tmp / 'replayed').exists(), 'Saved command ran')
        require((tree(project), project.stat().st_mtime_ns) == initial, 'Project changed')
        require((profile / 'note.txt').read_text() == 'keep me too\n', 'Lost secondary file')
        check_backup(backup, original)

    quiet()
    print('PASS installed 0.7 saved synthetic turns, drafts and settings. Whole profile backed up.')
    install(app, new)
    require(tree(profile) == original, 'Upgrade touched the profile')
    quiet()
    first = open_and_save(app, project, env, observe=10)
    check_saved(before, first)
    quiet()
    second = open_and_save(app, project, env)
    check_saved(before, second)
    require(first == second, 'Snapshot changed on restart')
    quiet()
    print('PASS 0.8 upgrade and restart, stable chat IDs, drafts, histories and preferences')
    negative_checks(tmp, before, second, new, backup, original)

    upgraded = tree(profile)
    uninstall(app)
    require(tree(profile) == upgraded, 'Uninstall touched the profile')
    quiet()
    install(app, old)
    require(tree(profile) == upgraded, 'Reinstall touched the profile')
    profile.rename(tmp / 'upgraded')
    shutil.copytree(backup, profile)
    check_backup(profile, original)
    require(open_and_save(app, project, env) == before, '0.7 rollback changed saved data')
    quiet()
    print('PASS uninstalled 0.8, reinstalled 0.7, restored backup and opened the original data')

    if WINDOWS:
        def try_busy(client):
            # Windows can deny reads of session.lock while Molt holds it.
            sessions = profile / 'sessions.json'
            live = sessions.read_bytes()
            result = sp.run([new.installer, *SILENT, '/RESTARTEXITCODE=42'], timeout=120)
            binary = app / EXE
            versions = {b.executable_sha256: b.version for b in (old, new)}
            found = versions.get(package.digest(binary), 'unknown') if binary.exists() else 'missing'
            print(f'0.8 setup while 0.7 open: exit {result.returncode} (42 = reboot), program {found}')
            print(f'0.7 still open: {client.poll() is None}')
            require(sessions.read_bytes() == live, 'Busy install changed sessions.json')

        saved = tree(profile)
        require(open_and_save(app, project, env, while_open=try_busy) == before,
                'Profile damaged after busy install')
        quiet()
        closed = tree(profile)
        # A normal 0.7 close rewrites the snapshot and the lock timestamp.
        require({p: f[2] for p, f in closed.items()} == {p: f[2] for p, f in saved.items()},
                'Busy install changed profile contents')
        install(app, new)
        require(tree(profile) == closed, 'Normal retry touched the profile')
        check_saved(before, open_and_save(app, project, env))
        quiet()
        print('PASS Windows normal upgrade after busy attempt')
    final = tree(profile)
    uninstall(app)
    require(tree(profile) == final, 'Final removal touched the profile')
    quiet()
    print('PASS no shell marker, Ollama connection or project change')


def main():
    require(os.getenv('RUNNER_ENVIRONMENT') == 'github-hosted' and os.getenv('GITHUB_ACTIONS') == 'true',
            'Install tests require a disposable hosted runner')
    require(sys.platform in ('darwin', 'win32'), 'Run on macOS or Windows')
    started = time.monotonic()
    with tempfile.TemporaryDirectory() as directory:
        tmp = Path(directory).resolve()
        old, new = builds(tmp)
        with upgrade.Listener(('127.0.0.1', 11434), upgrade.Ollama) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                with temporary_home(tmp) as home:
                    trial(tmp, home, old, new, server)
            finally:
                server.shutdown()
                thread.join()
            require(server.calls == 0, 'Unexpected Ollama connection')
    print(f'PASS installed upgrade and rollback in {time.monotonic() - started:.1f}s')


if __name__ == '__main__':
    main()
