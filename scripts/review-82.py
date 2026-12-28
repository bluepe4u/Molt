"""Throwaway review of PR 82: what a person sees, what a late failure leaves,
and whether the new checks notice a broken fix. Windows only, not for merging."""
import _winapi, base64, importlib, json, os, shutil, stat, subprocess as sp, sys, tempfile, threading, time, winreg
from contextlib import contextmanager
from pathlib import Path
import package
t = importlib.import_module('test-installed-upgrade')
u = t.upgrade
ISS = package.ROOT / 'scripts/windows.iss'
GOOD = ISS.read_text()
MAIN = u.git('show', '9a2356d7a58b5e037a428bf519e21d24262aedfc:scripts/windows.iss').decode()
APP = Path(os.environ['LOCALAPPDATA']) / 'Programs/Molt'
KEY = r'Software\Microsoft\Windows\CurrentVersion\Uninstall\bluepe4u.Molt_is1'

def build(tmp, name, text):
    ISS.write_text(text)
    try:
        stage = tmp / f'stage-{name}'; stage.mkdir()
        out = tmp / f'{name}.exe'
        exe = package.windows(stage, package.ROOT / 'target/release/molt.exe', '0.8.0', out)
        return t.Build('0.8.0', out, package.digest(exe))
    finally:
        ISS.write_text(GOOD)

def edit(*edits):
    text = GOOD
    for a, b in edits:
        assert a in text, a
        text = text.replace(a, b)
    return text

def clean():
    if (APP / 'molt.exe').is_file(): os.chmod(APP / 'molt.exe', stat.S_IWRITE)
    for un in sorted(APP.glob('unins*.exe')) if APP.exists() else []:
        sp.run([un, *t.SILENT], timeout=120); time.sleep(2)
    shutil.rmtree(APP, ignore_errors=True)
    t.start_link().unlink(missing_ok=True)
    try: winreg.DeleteKey(winreg.HKEY_CURRENT_USER, KEY)
    except OSError: pass

def registered():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, KEY) as k:
            return winreg.QueryValueEx(k, 'DisplayVersion')[0]
    except OSError:
        return 'none'

SHOT = r'''
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
$b = [Windows.Forms.SystemInformation]::VirtualScreen
$i = New-Object Drawing.Bitmap $b.Width, $b.Height
[Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
$i.Save($env:OUT, [Drawing.Imaging.ImageFormat]::Png)
$root = [Windows.Automation.AutomationElement]::RootElement
$all = [Windows.Automation.Condition]::TrueCondition
Add-Type -Namespace W -Name Api -MemberDefinition '[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);'
$found = $null; $top = $null
foreach ($w in $root.FindAll('Children', $all)) {
    $p = Get-Process -Id $w.Current.ProcessId -ErrorAction SilentlyContinue
    if ($p.ProcessName -notmatch '^(fixed|main)') { continue }
    $top = $w
    "WINDOW [$($p.ProcessName)] $($w.Current.Name)"
    foreach ($n in $w.FindAll('Descendants', $all)) {
        if ($n.Current.Name) { "  $($n.Current.ControlType.ProgrammaticName) $($n.Current.ClassName): $($n.Current.Name)" }
        if (!$found -and $env:PRESS -and $n.Current.Name -like $env:PRESS -and $n.Current.ControlType.ProgrammaticName -ne 'ControlType.Text') { $found = $n }
    }
}
if ($env:PRESS) {
    if ($found) {
        $h = [IntPtr]$found.Current.NativeWindowHandle
        "  >>> pressing $($found.Current.Name) [$($found.Current.ControlType.ProgrammaticName), handle $h]"
        $pattern = $null
        if ($found.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) { $pattern.Invoke() }
        else { [void][W.Api]::PostMessage($h, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero) }
    } elseif ($env:KEYS -and $top) {
        "  >>> sending keys $env:KEYS"
        [void][W.Api]::SetForegroundWindow([IntPtr]$top.Current.NativeWindowHandle)
        [Windows.Forms.SendKeys]::SendWait($env:KEYS)
    } else { "  >>> nothing named $env:PRESS" }
}
'''
def look(tmp, label, press='', keys=''):
    out = tmp / f'{label}.png'
    try:
        r = sp.run(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', SHOT],
                   env=dict(os.environ, OUT=str(out), PRESS=press, KEYS=keys), capture_output=True, text=True, timeout=60)
    except sp.TimeoutExpired as e:
        r = sp.CompletedProcess([], 1, str(e.stdout), 'TIMED OUT')
    print(f'--- {label}\n{r.stdout}{r.stderr[:600]}', flush=True)
    if out.exists():
        data = base64.b64encode(out.read_bytes()).decode()
        print(f'PNG-BEGIN {label}')
        for n in range(0, len(data), 4000): print('PNG', data[n:n+4000])
        print(f'PNG-END {label}', flush=True)
    return r.stdout


def state(old, new, before=None):
    now = t.payload(APP) if APP.exists() else {}
    exe = {old.executable_sha256: '0.7.0', new.executable_sha256: '0.8.0'}.get(now.get(t.EXE), 'missing')
    changed = '' if before is None else sorted(str(k) for k in set(now) | set(before) if now.get(k) != before.get(k))
    print(f'STATE program {exe}, Installed apps {registered()}, shortcut {t.start_link().exists()}, changed {changed}, files {sorted(map(str, now))}', flush=True)

@contextmanager
def scenario(name, old=None):
    print(f'\n===== {name}', flush=True)
    clean()
    if old: sp.run([old.installer, *t.SILENT], check=True, timeout=120)
    try: yield
    except Exception as e: print(f'SCENARIO ERROR {name}: {type(e).__name__}: {str(e)[-500:]}', flush=True)

@contextmanager
def deny_write():
    h = _winapi.CreateFile(str(APP / 'molt.exe'), _winapi.GENERIC_READ, 1, 0, 3, 0, 0)  # share read only
    try: yield
    finally: _winapi.CloseHandle(h)

def review(tmp, old, fixed, main):
    home = tmp / 'review-home'; profile = home / '.molt'; profile.mkdir(parents=True)
    project = tmp / 'review-project'; project.mkdir()
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home), MOLT_REDUCED_MOTION='1')
    print('PAYLOAD', sorted(map(str, t.payload(tmp / 'stage-fixed/payload'))))

    with scenario('Molt open: Retry while it is still open, then Cancel', old):
        before = t.payload(APP)
        with t.window(APP, project, env):
            with t.visible_setup(fixed.installer) as s:
                t.button(s, 'Install'); t.button(s, 'Retry', t.BUSY, click=False)
                look(tmp, 'open')
                t.button(s, 'Retry', t.BUSY); time.sleep(1)
                t.button(s, 'Cancel', t.BUSY)
                print('exit', s.wait(timeout=60))
            print('CHANGED', {k for k in set(before) | set(t.payload(APP)) if before.get(k) != t.payload(APP).get(k) and not str(k).endswith('.dll')}, 'registered', registered())

    for name, b in (('fixed', fixed), ('main', main)):
        with scenario(f'{name}: Molt closed, molt.exe marked read-only', old):
            before = t.payload(APP)
            os.chmod(APP / 'molt.exe', stat.S_IREAD)
            print('silent exit', sp.run([b.installer, *t.SILENT], timeout=120).returncode); state(old, b, before)
            clean(); sp.run([old.installer, *t.SILENT], check=True, timeout=120)
            os.chmod(APP / 'molt.exe', stat.S_IREAD)
            with t.visible_setup(b.installer) as s:
                t.button(s, 'Install'); time.sleep(6)
                look(tmp, f'readonly-{name}')
                if name == 'fixed':
                    for _ in range(3): t.button(s, 'Retry', t.BUSY); time.sleep(1)
                    t.button(s, 'Cancel', t.BUSY)
                else:
                    t.button(s, 'Remove the read-only attribute and try again'); t.button(s, 'Finish')
                print('exit', s.wait(timeout=60))
            state(old, b, before)
        with scenario(f'{name}: Molt closed, another program holds molt.exe', old):
            before = t.payload(APP)
            with deny_write(), t.visible_setup(b.installer) as s:
                t.button(s, 'Install'); time.sleep(8)
                look(tmp, f'held-{name}')
            state(old, b, before)

    with scenario('late failure, Skip, then use what is left', old):
        seed = t.prepare(project)
        (profile / 'sessions.json').write_text(json.dumps(dict(schema=1, data=seed)), encoding='utf-8')
        saved = t.open_and_save(APP, project, env)
        before = t.payload(APP)
        with (APP / 'molt.exe').open('rb'), t.visible_setup(fixed.installer) as s:
            t.button(s, 'Install'); t.button(s, 'Skip this file (not recommended)')
            t.button(s, 'OK', t.FAILED, click=False); look(tmp, 'late'); t.button(s, 'OK', t.FAILED)
            print('exit', s.wait(timeout=60))
        state(old, fixed, before)
        print('0.7 opens, saves and keeps its data:', t.open_and_save(APP, project, env) == saved)
        sp.run([APP / 'unins000.exe', *t.SILENT], timeout=120); time.sleep(3)
        print('after uninstalling what is left:'); state(old, fixed)

    for name, b in (('fixed', fixed), ('main', main)):
        with scenario(f'{name}: first install, molt.exe cannot be written, Skip'):
            (APP / 'molt.exe').mkdir(parents=True)
            (APP / 'molt.exe/block').write_text('x')
            with t.visible_setup(b.installer) as s:
                t.button(s, 'Install'); time.sleep(8)
                look(tmp, f'first-{name}-1')
                t.button(s, 'Skip this file (not recommended)')
                time.sleep(4); look(tmp, f'first-{name}-2')
                t.button(s, *(('OK', t.FAILED) if name == 'fixed' else ('Finish',)))
                print('exit', s.wait(timeout=60))
            state(old, b)
    clean()

SUGGESTED = lambda: edit(
    ("Busy = 'Molt is open. Quit Molt, then try again.'", "Busy = 'Setup can\'\'t replace Molt. If Molt is open, quit it, then try again.'"),
    ("Failed = 'Molt was not installed. Quit Molt, then run Setup again.'", "Failed = 'Molt was not installed. If Molt is open, quit it, then run Setup again.'"),
    ("  Probe: TFileStream;\n", "  Probe: TFileStream;\n  Found: TFindRec;\n  ReadOnly: Boolean;\n"),
    ("  { Windows refuses write access to a running image", "  if FindFirst(Path, Found) then\n  begin\n    ReadOnly := (Found.Attributes and 1) <> 0;\n    FindClose(Found);\n    if ReadOnly then\n      Exit;\n  end;\n\n  { Windows refuses write access to a running image"))
BUSY2 = "Setup can't replace Molt. If Molt is open, quit it, then try again."
FAILED2 = 'Molt was not installed. If Molt is open, quit it, then run Setup again.'

def code(path):
    try:
        _winapi.CloseHandle(_winapi.CreateFile(str(path), 0x40000000, 7, 0, 3, 0, 0)); return 'writable'
    except OSError as e: return f'refused, code {e.winerror}'

def second(tmp, old, fixed, main):
    sugg = build(tmp, 'fixed2', SUGGESTED())
    home = tmp / 'review-home'; home.mkdir()
    project = tmp / 'review-project'; project.mkdir()
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home), MOLT_REDUCED_MOTION='1')
    with scenario('why Windows refuses the write', old):
        print('PROBE closed:', code(APP / 'molt.exe'))
        with t.window(APP, project, env): print('PROBE Molt open:', code(APP / 'molt.exe'))
        with deny_write(): print('PROBE held by another program:', code(APP / 'molt.exe'))
        os.chmod(APP / 'molt.exe', stat.S_IREAD); print('PROBE read-only:', code(APP / 'molt.exe'))
    with scenario('suggested: Molt open, Cancel', old):
        with t.window(APP, project, env), t.visible_setup(sugg.installer) as s:
            t.button(s, 'Install'); t.button(s, 'Cancel', BUSY2); print('exit', s.wait(timeout=60))
        state(old, sugg)
    for pick in ('Remove the read-only attribute and try again', 'Keep the existing file'):
        with scenario(f'suggested: read-only, {pick}', old):
            os.chmod(APP / 'molt.exe', stat.S_IREAD)
            with t.visible_setup(sugg.installer) as s:
                t.button(s, 'Install'); t.button(s, pick)
                t.button(s, *(('OK', FAILED2) if pick[0] == 'K' else ('Finish',)))
                print('exit', s.wait(timeout=60))
            state(old, sugg)
    for name, b in (('fixed', fixed), ('main', main)):
        with scenario(f'{name}: first install, molt.exe cannot be written, Skip'):
            with t.visible_setup(b.installer) as s:
                t.button(s, 'Next'); t.button(s, 'Install', click=False)
                (APP / 'molt.exe').mkdir(parents=True); (APP / 'molt.exe/block').write_text('x')
                t.button(s, 'Install'); time.sleep(8); look(tmp, f'first-{name}')
                t.button(s, 'Skip this file (not recommended)')
                t.button(s, *(('OK', t.FAILED) if name == 'fixed' else ('Finish',)))
                print('exit', s.wait(timeout=60))
            state(old, b)
    clean()

def broken(tmp, old):
    variants = {
        'no check before copying': edit(('if CurStep = ssInstall then', 'if False then')),
        'no check of the installed program': edit(('  Result := ProgramVerified;', '  ProgramVerified := True; Result := True;')),
        'failure reported with exit 0': edit(('Result := 4;', 'Result := 0;')),
        'Setup closes Molt itself': edit(('  ProgramVerified: Boolean;\n', '  ProgramVerified: Boolean;\n  Code: Integer;\n'),
            ('      Log(Busy);\n', "      Log(Busy);\n      Exec(ExpandConstant('{sys}\\taskkill.exe'), '/F /IM molt.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);\n      Sleep(500);\n")),
    }
    with u.Listener(('127.0.0.1', 11434), u.Ollama) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        for n, (name, text) in enumerate(variants.items()):
            print(f'\n===== broken fix: {name}', flush=True)
            b = build(tmp, f'v{n}', text)
            base = Path(tempfile.mkdtemp(dir=tmp)); shutil.copytree(tmp / 'stage', base / 'stage')
            try:
                with t.temporary_home(base) as home: t.trial(base, home, old, b, server)
                print(f'RESULT {name}: ACCEPTED', flush=True)
            except Exception as e:
                print(f'RESULT {name}: caught by {type(e).__name__}: {str(e)[-300:]}', flush=True)
            clean()
        server.shutdown()

t.require(os.getenv('RUNNER_ENVIRONMENT') == 'github-hosted', 'hosted runner only')
with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
    tmp = Path(d).resolve()
    old, new = t.builds(tmp)
    if sys.argv[1] == 'look': second(tmp, old, build(tmp, 'fixed', GOOD), build(tmp, 'main', MAIN))
    else: broken(tmp, old)
