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
import stat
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


BUSY = "Setup can't replace Molt. If Molt is open, quit it, then try again."
REMOVE_BUSY = "Uninstall can't remove Molt. If Molt is open, quit it, then try again."
CONFIRM_REMOVE = 'Are you sure you want to completely remove Molt and all of its components?'
REMOVED = 'Molt was successfully removed from your computer.'
FAILED = 'Molt was not installed. If Molt is open, quit it, then run Setup again.'


@contextmanager
def visible_setup(installer):
    setup = sp.Popen([installer, '/SP-', '/NORESTART', '/RESTARTEXITCODE=42'])
    try:
        yield setup
    finally:
        if setup.poll() is None:
            # Include Inno's child wizard if an assertion or a UI wait failed.
            sp.run(['taskkill', '/PID', str(setup.pid), '/T', '/F'], timeout=15)


def button(setup, caption, message='', *, click=True, wait_for_child=False):
    # Restrict UI Automation to this installer's child process. Inno's Delphi
    # buttons and task dialog command links don't all expose InvokePattern.
    powershell(r"""
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    Add-Type 'using System;
        using System.Runtime.InteropServices;
        public class SetupButton {
            [DllImport("user32.dll")]
            public static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
        }'
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $all = [System.Windows.Automation.Condition]::TrueCondition
    $scope = [System.Windows.Automation.TreeScope]
    $end = (Get-Date).AddSeconds(30)
    do {
        Start-Sleep -Milliseconds 200
        $child = Get-CimInstance Win32_Process -Filter "ParentProcessId = $env:SETUP_PID"
        $controls = @($root.FindAll($scope::Children, $all) | Where-Object {
            $child.ProcessId -contains $_.Current.ProcessId
        } | ForEach-Object { $_.FindAll($scope::Descendants, $all) } | ForEach-Object {
            $_.Current
        } | Where-Object { !$_.IsOffscreen -and $_.Name })
        $buttons = @($controls | Where-Object {
            # The wizard also has a Cancel button behind the modal message.
            (!$env:MESSAGE -or $_.ClassName -ne 'TNewButton') -and
            $_.ClassName -in 'TNewButton','Button','CCCommandLink' -and $_.IsEnabled -and
            $_.Name.Replace('&','') -eq $env:CAPTION
        })
        if ($buttons.Count -eq 1 -and (!$env:MESSAGE -or $controls.Name -contains $env:MESSAGE)) {
            Write-Host "Setup [$env:MESSAGE] $env:ACTION $($buttons[0].Name)"
            if ($env:ACTION -eq 'click' -and ![SetupButton]::PostMessage(
                    $buttons[0].NativeWindowHandle, 0xF5, 0, 0)) { throw 'BM_CLICK failed' }
            return
        }
        # The original uninstaller exits before its child displays the final message.
    } while ((Get-Date) -lt $end -and ($env:WAIT_FOR_CHILD -or
             (Get-Process -Id $env:SETUP_PID -ErrorAction SilentlyContinue)))
    $controls | Format-Table ClassName, Name, IsEnabled -Wrap
    throw "Did not find $env:CAPTION with '$env:MESSAGE'"
    """, SETUP_PID=str(setup.pid), CAPTION=caption, MESSAGE=message,
         WAIT_FOR_CHILD='1' if wait_for_child else '', ACTION='click' if click else 'saw')


def registration():
    import winreg
    key = r'Software\Microsoft\Windows\CurrentVersion\Uninstall\bluepe4u.Molt_is1'
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as handle:
        info = winreg.QueryInfoKey(handle)
        return info, [winreg.EnumValue(handle, i) for i in range(info[1])]


def start_link():
    return Path(os.environ['APPDATA']) / 'Microsoft/Windows/Start Menu/Programs/Molt.lnk'


def busy_state(app, profile):
    link = start_link()
    # Windows denies reads of session.lock until Molt exits. Check its metadata
    # now and compare all profile contents again after a normal window close.
    live = {p.relative_to(profile): (p.stat().st_mtime_ns, p.stat().st_size,
                                    package.digest(p) if p.is_file() and p.name != 'session.lock' else None)
            for p in profile.rglob('*')}
    return tree(app), registration(), (link.stat().st_mtime_ns, package.digest(link)), live


def refused(code):
    require(code not in (0, 42), f'Installer reported success or requested a restart (exit {code})')


def busy_installs(app, project, env, old, new, before, quiet):
    profile = Path(env['HOME']) / '.molt'

    def try_busy(client):
        sessions = profile / 'sessions.json'
        saved_sessions = sessions.read_bytes()
        live = busy_state(app, profile)

        def unchanged():
            require(client.poll() is None, 'Setup closed Molt')
            require(sessions.read_bytes() == saved_sessions, 'Busy install changed sessions.json')
            require(busy_state(app, profile) == live, 'Busy install changed files, entry, link or profile')
            check_program(app / EXE, old)
            windows_entries(app, old.version)

        result = sp.run([new.installer, *SILENT, '/RESTARTEXITCODE=42'], timeout=120)
        refused(result.returncode)
        unchanged()
        print(f'PASS silent refusal (exit {result.returncode}), 0.7 still open and unchanged')
        with visible_setup(new.installer) as setup:
            button(setup, 'Install')
            button(setup, 'Cancel', BUSY)
            refused(setup.wait(timeout=60))
        unchanged()
        print(f'PASS visible cancel (exit {setup.returncode}), 0.7 still open and unchanged')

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
    print('PASS Windows normal upgrade after busy attempt')


def retry_visible(app, project, env, old, new, before):
    profile = Path(env['HOME']) / '.molt'
    with visible_setup(new.installer) as setup:
        def prompt(client):
            live = busy_state(app, profile)
            button(setup, 'Install')
            button(setup, 'Retry', BUSY, click=False)
            require(client.poll() is None and busy_state(app, profile) == live,
                    'Setup changed the installation or closed Molt before Retry')

        require(open_and_save(app, project, env, while_open=prompt) == before, 'Busy retry damaged 0.7')
        closed = tree(profile)
        check_program(app / EXE, old)
        button(setup, 'Retry', BUSY)
        button(setup, 'Finish')
        require(setup.wait(timeout=60) == 0, 'Retry failed')
    require(tree(profile) == closed, 'Visible retry touched the profile')
    check_program(app / EXE, new)
    windows_entries(app, new.version)
    print('PASS visible retry after closing 0.7 installed 0.8')


@contextmanager
def held_program(program, sharing):
    import _winapi as win
    handle = win.CreateFile(str(program), win.GENERIC_READ, sharing, win.NULL,
                            win.OPEN_EXISTING, 0, win.NULL)
    try:
        yield
    finally:
        win.CloseHandle(handle)


def held_by_another_program(app, profile, old, new):
    # Molt is closed. Share reads only, so Setup's write probe fails.
    # The ordinary Python handle in skip_copy allows that probe.
    before = busy_state(app, profile)
    share_read = 1
    with held_program(app / EXE, share_read):
        with visible_setup(new.installer) as setup:
            button(setup, 'Install')
            button(setup, 'Retry', BUSY)
            button(setup, 'Cancel', BUSY)
            refused(setup.wait(timeout=60))
    require(busy_state(app, profile) == before, 'Cancel changed files, entry, link or profile')
    check_program(app / EXE, old)
    windows_entries(app, old.version)
    print(f'PASS another program blocked writes, Cancel left 0.7 unchanged (exit {setup.returncode})')


def read_only_upgrade(app, old, new):
    program = app / EXE
    program.chmod(stat.S_IREAD)
    with visible_setup(new.installer) as setup:
        button(setup, 'Install')
        button(setup, 'Keep the existing file')
        button(setup, 'OK', FAILED)
        refused(setup.wait(timeout=60))
    check_program(program, old)
    windows_entries(app, old.version)
    require(program.stat().st_file_attributes & stat.FILE_ATTRIBUTE_READONLY,
            'Keep cleared the read-only attribute')
    print(f'PASS Keep left the read-only program and Installed apps at 0.7 (exit {setup.returncode})')

    with visible_setup(new.installer) as setup:
        button(setup, 'Install')
        button(setup, 'Remove the read-only attribute and try again')
        button(setup, 'Finish')
        require(setup.wait(timeout=60) == 0, 'Read-only upgrade failed')
    check_program(program, new)
    windows_entries(app, new.version)
    require(not program.stat().st_file_attributes & stat.FILE_ATTRIBUTE_READONLY,
            'Upgraded program is still read-only')
    print('PASS removed read-only attribute, program and Installed apps both 0.8')


def skip_copy(app, installer, *, baseline=False):
    # Python's Windows read handle shares read/write but not delete. The write
    # probe succeeds, then Inno cannot replace the file, just as if Molt opened
    # between those steps. Exercise the dangerous choice in the real dialog.
    with (app / EXE).open('rb'), visible_setup(installer) as setup:
        button(setup, 'Install')
        button(setup, 'Skip this file (not recommended)')
        if baseline:
            button(setup, 'Finish')
        else:
            button(setup, 'OK', FAILED)
        return setup.wait(timeout=60)


def old_recipe(tmp, new, revision):
    # Negative control: recompile the pre-fix recipe with the exact same 0.8
    # program in 0.7's disposable staging directory. Never change the checkout.
    stage = tmp / 'stage'
    shutil.copyfile(package.ROOT / 'target/release/molt.exe', stage / 'payload/molt.exe')
    check_program(stage / 'payload/molt.exe', new)
    (stage / 'windows.iss').write_bytes(upgrade.git('show', f'{revision}:scripts/windows.iss'))
    compiler = shutil.which('iscc') or Path(os.environ['ProgramFiles(x86)']) / 'Inno Setup 6/ISCC.exe'
    sp.run([compiler, '/Q', f'/DVersion={new.version}', 'windows.iss'], cwd=stage, check=True)
    return Build(new.version, stage / 'setup.exe', new.executable_sha256)


def failed_copy(tmp, app, old, new):
    revision = '9a2356d7a58b5e037a428bf519e21d24262aedfc'
    baseline = old_recipe(tmp, new, revision)
    code = skip_copy(app, baseline.installer, baseline=True)
    check_program(app / EXE, old)
    windows_entries(app, new.version)
    require(code == 0, 'Did not reproduce the original false success')
    must_fail(f'{revision[:7]} program 0.7, Installed apps 0.8', refused, code)
    uninstall(app)
    install(app, old)

    code = skip_copy(app, new.installer)
    refused(code)
    check_program(app / EXE, old)
    windows_entries(app, old.version)
    print(f'PASS skipped copy failed (exit {code}), program and Installed apps both 0.7')


def pending_deletes(app):
    import winreg
    key = r'SYSTEM\CurrentControlSet\Control\Session Manager'
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, key) as handle:
        try:
            paths, _ = winreg.QueryValueEx(handle, 'PendingFileRenameOperations')
        except FileNotFoundError:
            return []
    return [path for path in paths if str(app).lower() in path.lower()
            or path.lower().endswith(('\\molt.exe', '\\unins000.exe'))]


def silent_uninstall(app):
    return sp.run([app / 'unins000.exe', *SILENT, '/RESTARTEXITCODE=42'], timeout=120).returncode


def check_refusal(app, profile, saved, code):
    refused(code)
    require(busy_state(app, profile) == saved, 'Uninstall changed files, entry, link or profile')
    require(not pending_deletes(app), 'Uninstall scheduled a deletion at restart')


def blocked_uninstall(app, profile, new, client=None):
    saved = busy_state(app, profile)
    for mode in ('silent', 'visible Cancel'):
        if mode == 'silent':
            code = silent_uninstall(app)
        else:
            with visible_setup(app / 'unins000.exe') as setup:
                button(setup, 'Yes', CONFIRM_REMOVE)
                button(setup, 'Retry', REMOVE_BUSY)
                button(setup, 'Cancel', REMOVE_BUSY)
                code = setup.wait(timeout=60)
        if client is not None:
            require(client.poll() is None, 'Uninstaller closed Molt')
        check_refusal(app, profile, saved, code)
        check_program(app / EXE, new)
        windows_entries(app, new.version)
        print(f'PASS {mode} uninstall refused (exit {code}), installation and profile unchanged')


def finish_visible_uninstall(app, setup):
    button(setup, 'OK', REMOVED, wait_for_child=True)
    require(setup.wait(timeout=60) == 0, 'Visible removal failed')
    upgrade.until('visible uninstall cleanup', lambda: not app.exists())
    windows_entries(app)


def busy_uninstall(app, project, env, new):
    profile = Path(env['HOME']) / '.molt'
    install(app, new)
    installed = tree(app)
    saved = payload(profile)
    with window(app, project, env) as client:
        time.sleep(1)
        blocked_uninstall(app, profile, new, client)
    require(tree(app) == installed and payload(profile) == saved, 'Changed after quitting Molt')
    closed = busy_state(app, profile)
    time.sleep(121)
    require(busy_state(app, profile) == closed, 'Delayed change after quitting Molt')
    print('PASS files, entry, link and profile intact immediately and 121s after quitting Molt')

    # Leave the busy prompt open while the person quits.
    with visible_setup(app / 'unins000.exe') as setup:
        with window(app, project, env) as client:
            button(setup, 'Yes', CONFIRM_REMOVE)
            button(setup, 'Retry', REMOVE_BUSY, click=False)
            require(client.poll() is None, 'Uninstaller closed Molt before Retry')
            check_program(app / EXE, new)
            windows_entries(app, new.version)
        require(payload(profile) == saved, 'Profile changed before Retry')
        closed_profile = tree(profile)
        button(setup, 'Retry', REMOVE_BUSY)
        finish_visible_uninstall(app, setup)
    require(tree(profile) == closed_profile, 'Retry changed the profile')
    print('PASS visible Retry after quitting Molt removed everything and kept the profile')


def successful_uninstall(app, profile, visible, case):
    saved = tree(profile)
    if visible:
        with visible_setup(app / 'unins000.exe') as setup:
            button(setup, 'Yes', CONFIRM_REMOVE)
            finish_visible_uninstall(app, setup)
    else:
        uninstall(app)
    require(tree(profile) == saved, 'Removal changed the profile')
    require(not pending_deletes(app), 'Removal requires a restart')
    print(f'PASS {"visible" if visible else "silent"} uninstall {case}, profile intact')


def uninstall_file_cases(app, project, env, new):
    profile = Path(env['HOME']) / '.molt'
    install(app, new)
    saved = busy_state(app, profile)
    with visible_setup(app / 'unins000.exe') as setup:
        button(setup, 'No', CONFIRM_REMOVE)
        check_refusal(app, profile, saved, setup.wait(timeout=60))
    print('PASS declining uninstall kept the installation and profile')
    (app / EXE).unlink()
    successful_uninstall(app, profile, False, 'with program already missing')

    # FILE_SHARE_READ = 1, FILE_SHARE_WRITE = 2, FILE_SHARE_DELETE = 4.
    for sharing in (1, 3):
        print(f'Held without delete sharing ({sharing})')
        install(app, new)
        saved = tree(profile)
        with held_program(app / EXE, sharing):
            blocked_uninstall(app, profile, new)
        uninstall(app)
        require(tree(profile) == saved, 'Uninstall after releasing the file changed the profile')

    for visible in (False, True):
        install(app, new)
        (app / EXE).chmod(stat.S_IREAD)
        if not visible:
            print('Read-only and running')
            with window(app, project, env) as client:
                time.sleep(1)
                blocked_uninstall(app, profile, new, client)
            require((app / EXE).stat().st_file_attributes & stat.FILE_ATTRIBUTE_READONLY,
                    'Refusal cleared read-only')

        successful_uninstall(app, profile, visible, 'read-only')
        for sharing in (5, 7):
            install(app, new)
            with held_program(app / EXE, sharing):
                successful_uninstall(app, profile, visible, f'with delete sharing ({sharing})')


def failed_uninstall(tmp, app, project, env, new):
    revision = '23dab066e71e23f6da53226c54eb5226f66d7f64'
    install(app, old_recipe(tmp, new, revision))
    profile = Path(env['HOME']) / '.molt'
    with window(app, project, env) as client:
        saved = busy_state(app, profile)
        code = silent_uninstall(app)
        require(code == 0 and client.poll() is None, 'Did not reproduce the old busy uninstall')
        must_fail(f'{revision[:7]} busy uninstall', check_refusal, app, profile, saved, code)
    upgrade.until('old uninstaller cleanup', lambda: not (app / 'unins000.exe').exists())
    windows_entries(app)
    check_program(app / EXE, new)
    print('PASS reproduced false success: entry and link gone, program left behind')
    (app / EXE).unlink()
    app.rmdir()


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
        saved = tree(profile)
        held_by_another_program(app, profile, old, new)
        require(tree(profile) == saved, 'Cancel touched the profile')
        read_only_upgrade(app, old, new)
        require(tree(profile) == saved, 'Read-only upgrade touched the profile')
        quiet()
        uninstall(app)
        install(app, old)
        failed_copy(tmp, app, old, new)
        require(tree(profile) == saved, 'Skipped copy touched the profile')
        quiet()
        retry_visible(app, project, env, old, new, before)
        quiet()
        uninstall(app)
        install(app, old)
        busy_installs(app, project, env, old, new, before, quiet)
        quiet()
    final = tree(profile)
    uninstall(app)
    require(tree(profile) == final, 'Final removal touched the profile')
    quiet()
    if WINDOWS:
        busy_uninstall(app, project, env, new)
        quiet()
        uninstall_file_cases(app, project, env, new)
        quiet()
        failed_uninstall(tmp, app, project, env, new)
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
