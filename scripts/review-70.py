"""Throwaway: does PR 70's test notice really broken Windows installers, and
what does a person see when 0.8 is installed while 0.7 is open?"""
import base64, importlib, os, shutil, subprocess as sp, sys, tempfile, threading, time, winreg
from pathlib import Path
import package
t = importlib.import_module('test-installed-upgrade')
u = t.upgrade
ISS = package.ROOT / 'scripts/windows.iss'
GOOD = ISS.read_text()
APP = Path(os.environ['LOCALAPPDATA']) / 'Programs/Molt'

def variant(tmp, name, *edits):
    text = GOOD
    for a, b in edits:
        assert a in text, a
        text = text.replace(a, b)
    ISS.write_text(text)
    try:
        stage = tmp / f'stage-{name}'; stage.mkdir()
        out = tmp / f'{name}.exe'
        exe = package.windows(stage, package.ROOT / 'target/release/molt.exe', '0.8.0', out)
        return t.Build('0.8.0', out, package.digest(exe))
    finally:
        ISS.write_text(GOOD)

def clean():
    for un in sorted(APP.glob('unins*.exe')) if APP.exists() else []:
        sp.run([un, *t.SILENT], timeout=120); time.sleep(2)
    shutil.rmtree(APP, ignore_errors=True)

def registered():
    key = r'Software\Microsoft\Windows\CurrentVersion\Uninstall\bluepe4u.Molt_is1'
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as k:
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
    if ($p.ProcessName -notmatch '^(new|old|setup).*') { continue }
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

def state(before, new, old):
    now = t.payload(APP) if APP.exists() else {}
    exe = {old.executable_sha256: '0.7.0', new.executable_sha256: '0.8.0'}.get(now.get(t.EXE), 'missing or other')
    changed = sorted(str(k) for k in set(now) | set(before) if now.get(k) != before.get(k) and not str(k).endswith('.dll'))
    link = Path(os.environ['APPDATA']) / 'Microsoft/Windows/Start Menu/Programs/Molt.lnk'
    print(f'STATE program {exe}, Installed apps says {registered()}, shortcut {link.exists()}, changed files {changed}', flush=True)

def busy(tmp, home, old, new, how):
    print(f'\n===== 0.8 installer while 0.7 is open: {how}', flush=True)
    clean()
    sp.run([old.installer, *t.SILENT], check=True, timeout=120)
    project = tmp / f'p-{how}'; project.mkdir()
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home), MOLT_REDUCED_MOTION='1')
    before = t.payload(APP)
    setup = None
    try:
        with t.window(APP, project, env) as client:
            time.sleep(2)
            if how == 'silent':
                r = sp.run([new.installer, *t.SILENT], timeout=120)
                print('exit', r.returncode); state(before, new, old); return
            setup = sp.Popen([new.installer])
            time.sleep(6)
            look(tmp, f'{how}-1-start', 'Install', '{ENTER}')
            time.sleep(10)
            text = look(tmp, f'{how}-2-after-install')
            state(before, new, old)
            if how == 'skip':
                look(tmp, f'{how}-3-press-skip', '*Skip this file*', '%s')
                time.sleep(6)
                look(tmp, f'{how}-4-after-skip', 'Finish', '{ENTER}')
                time.sleep(3)
                print('setup exit', setup.poll()); state(before, new, old)
            elif how == 'cancel':
                look(tmp, f'{how}-3-press-cancel', '*Cancel installation*', '{ESC}')
                time.sleep(6)
                look(tmp, f'{how}-4-after-cancel', 'Finish', '{ENTER}')
                time.sleep(3)
                print('setup exit', setup.poll()); state(before, new, old)
        if how == 'retry':
            time.sleep(1)
            look(tmp, f'{how}-3-closed-molt-press-retry', '*Try again*', '%t')
            time.sleep(6)
            look(tmp, f'{how}-4-after-retry', 'Finish', '{ENTER}')
            time.sleep(3)
            print('setup exit', setup.poll()); state(before, new, old)
    except Exception as e:
        print(f'busy {how}: {type(e).__name__}: {e}', flush=True)
    finally:
        sp.run(['taskkill', '/F', '/T', '/IM', 'new.exe'], capture_output=True)
        sp.run(['taskkill', '/F', '/T', '/IM', 'new.tmp'], capture_output=True)

def main():
    t.require(os.getenv('RUNNER_ENVIRONMENT') == 'github-hosted', 'hosted runner only')
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
        tmp = Path(d).resolve()
        old, new = t.builds(tmp)
        plain = variant(tmp, 'new')
        home = tmp / 'busy-home'; home.mkdir()
        for how in ('skip', 'cancel', 'retry'):
            busy(tmp, home, old, plain, how)
        clean()

main()
