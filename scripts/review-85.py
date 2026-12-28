"""Throwaway review of PR 85: what the uninstaller's delete call can reach, what a
person sees, and whether the new checks notice a broken fix. Hosted Windows only."""
import _winapi, base64, importlib, json, os, shutil, stat, subprocess as sp, sys, tempfile, threading, time, traceback, winreg
from contextlib import contextmanager
from pathlib import Path
from types import SimpleNamespace
import package
t = importlib.import_module('test-installed-upgrade')
u = t.upgrade
ISS = package.ROOT / 'scripts/windows.iss'
GOOD = ISS.read_text()
MAIN = u.git('show', '23dab066e71e23f6da53226c54eb5226f66d7f64:scripts/windows.iss').decode()
APP = Path(os.environ['LOCALAPPDATA']) / 'Programs/Molt'
KEY = r'Software\Microsoft\Windows\CurrentVersion\Uninstall\bluepe4u.Molt_is1'
EXE = 'molt.exe'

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
        assert text.count(a) == 1, (text.count(a), a)
        text = text.replace(a, b)
    return text

def writable(path):
    for p in [path, *path.rglob('*')] if path.exists() else []:
        if not p.is_symlink():
            try: os.chmod(p, stat.S_IWRITE | stat.S_IREAD)
            except OSError: pass

def clean():
    # Disposable VM. Only this script starts Molt and its uninstaller here.
    for image in ('molt.exe', 'unins000.exe', '_unins.tmp', '_iu14D2N.tmp'):
        sp.run(['taskkill', '/F', '/IM', image], capture_output=True)
    time.sleep(1)
    if APP.is_junction(): os.rmdir(APP)
    if (APP / EXE).is_symlink():
        sp.run(['attrib', '-R', APP / EXE, '/L'], check=True); (APP / EXE).unlink()
    writable(APP); shutil.rmtree(APP, ignore_errors=True)
    assert not os.path.lexists(APP), files(APP)
    t.start_link().unlink(missing_ok=True)
    try: winreg.DeleteKey(winreg.HKEY_CURRENT_USER, KEY)
    except OSError: pass

def value(name):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, KEY) as k: return winreg.QueryValueEx(k, name)[0]
    except OSError: return None

def install(b, *args):
    sp.run([b.installer, *t.SILENT, *args], check=True, timeout=120)

def files(folder):
    """Every name below a folder, with content and read-only mark. Links are not followed."""
    out = {}
    for p in sorted(folder.rglob('*')) if folder.exists() else []:
        s = p.lstat(); ro = bool(s.st_file_attributes & stat.FILE_ATTRIBUTE_READONLY)
        out[str(p.relative_to(folder))] = ('link' if p.is_symlink() else 'dir' if p.is_dir() else package.digest(p)[:12], ro)
    return out

def silent(app=APP):
    code = sp.run([app / 'unins000.exe', *t.SILENT, '/RESTARTEXITCODE=42'], timeout=120).returncode
    time.sleep(3)
    return code

def left(app=APP):
    return f"entry {value('DisplayVersion')}, shortcut {t.start_link().exists()}, molt.exe {os.path.lexists(app / EXE)}, folder {sorted(files(app))}"

SHOT = r'''
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
$b = [Windows.Forms.SystemInformation]::VirtualScreen
$i = New-Object Drawing.Bitmap $b.Width, $b.Height
[Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
$i.Save($env:OUT, [Drawing.Imaging.ImageFormat]::Png)
$all = [Windows.Automation.Condition]::TrueCondition
foreach ($w in [Windows.Automation.AutomationElement]::RootElement.FindAll('Children', $all)) {
    $p = Get-Process -Id $w.Current.ProcessId -ErrorAction SilentlyContinue
    if ($p.ProcessName -notmatch '^(_|unins)') { continue }
    "WINDOW [$($p.ProcessName)] $($w.Current.Name)"
    foreach ($n in $w.FindAll('Descendants', $all)) { if ($n.Current.Name) { "  $($n.Current.ClassName): $($n.Current.Name)" } }
}
'''
def look(tmp, label):
    out = tmp / f'{label}.png'
    r = sp.run(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', SHOT],
               env=dict(os.environ, OUT=str(out)), capture_output=True, text=True, timeout=60)
    print(f'--- {label}\n{r.stdout}{r.stderr[:600]}', flush=True)
    if out.exists():
        data = base64.b64encode(out.read_bytes()).decode()
        print(f'PNG-BEGIN {label}')
        for n in range(0, len(data), 4000): print('PNG', data[n:n+4000])
        print(f'PNG-END {label}', flush=True)

@contextmanager
def scenario(name):
    print(f'\n===== {name}', flush=True)
    clean()
    try: yield
    except Exception: print(f'SCENARIO ERROR {name}: {traceback.format_exc()[-900:]}', flush=True)

def person(folder):
    """What a person could keep beside or below Molt, half of it read-only."""
    for n, name in enumerate(['.molt/sessions.json', '.molt/settings.json', '.molt/private/keep.txt', 'notes.txt',
                              'molt.exe.bak', 'my molt.exe', 'docs/letter.txt', 'molt/molt.exe']):
        p = folder / name; p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(f'person {name}')
        if n % 2: os.chmod(p, stat.S_IREAD)
    return files(folder)

def kept(before, folder):
    now = files(folder); gone = [k for k in before if now.get(k) != before[k]]
    return 'ALL KEPT' if not gone else f'LOST OR CHANGED {gone}'

def reach(tmp, fixed, main, follows, env, project, profile):
    for name, b in (('fixed', fixed), ('main', main)):
        with scenario(f'{name}: Windows permission to delete is missing'):
            install(b); names = {p.name for p in APP.rglob('*')}; me = os.environ['USERNAME']
            sp.run(['icacls', APP / EXE, '/deny', f'{me}:(DE)'], check=True, capture_output=True)
            sp.run(['icacls', APP, '/deny', f'{me}:(DC)'], check=True, capture_output=True)
            def now(): left = {p.name for p in APP.rglob('*')}; return f"entry {value('DisplayVersion')}, shortcut {t.start_link().exists()}, missing {sorted(names - left)}"
            try: print('exit', silent(), '|', now())
            finally:
                sp.run(['icacls', APP, '/remove:d', me], capture_output=True); sp.run(['icacls', APP / EXE, '/remove:d', me], capture_output=True)
            if (APP / 'unins000.exe').exists(): print('after the permission is back: exit', silent(), '|', now(), APP.exists())
    # Is one second enough before the test takes its "nothing changed" picture?
    (profile / 'sessions.json').write_text(json.dumps(dict(schema=1, data=t.prepare(project))), encoding='utf-8')
    for label in ['first open of this data'] + [f'later open {n}' for n in range(1, 9)]:
        with scenario(f'when Molt writes after opening: {label}'):
            install(fixed); path = profile / 'sessions.json'; old = path.stat().st_mtime_ns
            with t.window(APP, project, env):
                start = time.monotonic(); seen = []
                while time.monotonic() - start < 6:
                    try: m = path.stat().st_mtime_ns
                    except OSError: m = old
                    if m != old: seen.append(round(time.monotonic() - start, 2)); old = m
                    time.sleep(.05)
                print('writes seconds after the window opened:', seen)
    clean()

FLAGS = 'DispositionDelete or PosixSemantics or ForceImageCheck or IgnoreReadOnly'
CLOSE = "function CloseFileHandle(FileHandle: THandle): BOOL;\n"
SILENT = '      if UninstallSilent then\n        Abort;\n'
ASK = '      if MsgBox(RemoveBusy, mbError, MB_RETRYCANCEL) <> IDRETRY then\n        Abort;\n'
STEP = '  if CurUninstallStep = usUninstall then\n    while not RemoveProgram do'
def variants():
    after = lambda what: edit((STEP, f'  if CurUninstallStep = usPostUninstall then\n    {what};\n' + STEP))
    return {
        'the fix as it is': GOOD,
        'open read-only Molt is not checked': edit((FLAGS, FLAGS.replace(' or ForceImageCheck', ''))),
        'read-only is not ignored': edit((FLAGS, FLAGS.replace(' or IgnoreReadOnly', ''))),
        'silent carries on': edit((SILENT, SILENT.replace('Abort', 'Break'))),
        'Cancel carries on': edit((ASK, ASK.replace('Abort', 'Break'))),
        'held file counted as removed': edit(('(ErrorCode = 3);', '(ErrorCode = 3) or (ErrorCode = 32);')),
        'open Molt counted as removed': edit(('(ErrorCode = 3);', '(ErrorCode = 3) or (ErrorCode = 5);')),
        'check comes after the removal': edit((STEP, STEP.replace('usUninstall', 'usPostUninstall'))),
        'clears the read-only mark first': edit(
            (CLOSE, "function Attributes(Path: String; Value: DWORD): BOOL;\n  external 'SetFileAttributesW@kernel32.dll stdcall uninstallonly';\n" + CLOSE),
            ('  FileHandle := OpenFileForRemoval(', '  Attributes(Path, 128);\n  FileHandle := OpenFileForRemoval(')),
        'closes Molt itself': edit(('procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);\nbegin\n',
            'procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);\nvar\n  Code: Integer;\nbegin\n'),
            ('      Log(RemoveBusy);\n', "      Log(RemoveBusy);\n      Exec(ExpandConstant('{sys}\\taskkill.exe'), '/F /IM molt.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);\n      Sleep(500);\n")),
        "deletes the person's data": after("DelTree(ExpandConstant('{%USERPROFILE}\\.molt\\*'), False, True, True)"),
        'deletes the whole program folder': after("DelTree(ExpandConstant('{app}'), True, True, True)"),
        'asks Windows to delete at restart': edit(
            (CLOSE, "function Later(Path: String; Target: UINT_PTR; Value: DWORD): BOOL;\n  external 'MoveFileExW@kernel32.dll stdcall uninstallonly';\n" + CLOSE),
            ('      Log(RemoveBusy);\n', "      Log(RemoveBusy);\n      Later(ExpandConstant('{app}\\molt.exe'), 0, 4);\n")),
    }

def differences(app, profile, saved, code):
    now = t.busy_state(app, profile)
    for label, a, b in zip(('program folder', 'entry', 'shortcut', 'profile'), saved, now):
        if a != b: print('DIFFERS', label, {k: (a.get(k), b.get(k)) for k in {*a, *b} if a.get(k) != b.get(k)} if isinstance(a, dict) else '')
    return real_refusal(app, profile, saved, code)
real_refusal, t.check_refusal = t.check_refusal, differences

def broken(tmp, env, project, home):
    # The 121-second wait looks for late changes. No variant makes one, so shorten it.
    real = time.sleep
    t.time = SimpleNamespace(sleep=lambda s: real(min(s, 3)), monotonic=time.monotonic)
    skip = ('open read-only Molt is not checked', 'read-only is not ignored', 'silent carries on', 'Cancel carries on', 'check comes after the removal', 'closes Molt itself')
    todo = [(k, v) for k, v in variants().items() if k not in skip]
    todo[1:1] = [(f'the fix as it is, again {n}', GOOD) for n in range(2, 6)]
    for n, (name, text) in enumerate(todo):
        print(f'\n===== {name}', flush=True)
        try: b = build(tmp, f'v{n}', text)
        except Exception as e: print(f'RESULT {name}: DID NOT BUILD {e}', flush=True); continue
        profile = home / '.molt'; writable(profile)
        for p in profile.iterdir(): shutil.rmtree(p) if p.is_dir() else p.unlink()
        (profile / 'sessions.json').write_text(json.dumps(dict(schema=1, data=t.prepare(project))), encoding='utf-8')
        (profile / 'note.txt').write_text('keep me too\n')
        clean(); install(b); t.open_and_save(APP, project, env, observe=3)
        for part in (t.busy_uninstall,):
            clean()
            try:
                part(APP, project, env, b); print(f'RESULT {name}: {part.__name__} ACCEPTED', flush=True)
            except Exception as e:
                where = [f.name for f in traceback.extract_tb(e.__traceback__) if f.name not in ('broken', 'require', 'run')]
                print(f'RESULT {name}: {part.__name__} caught in {where}: {type(e).__name__}: {str(e)[-160:]}', flush=True)
        clean()

t.require(os.getenv('RUNNER_ENVIRONMENT') == 'github-hosted', 'hosted runner only')
sp.run(['cargo', 'build', '--release', '--locked', '--bin', 'molt'], cwd=package.ROOT, check=True)
with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
    tmp = Path(d).resolve(); project = tmp / 'Offline Project'; project.mkdir(); (project / 'example.txt').write_text('unchanged\n')
    APP.parent.mkdir(parents=True, exist_ok=True)
    with u.Listener(('127.0.0.1', 11434), u.Ollama) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        with t.temporary_home(tmp) as home:
            env = dict(os.environ, HOME=str(home), USERPROFILE=str(home), CFFIXED_USER_HOME=str(home), MOLT_REDUCED_MOTION='1')
            if sys.argv[1] == 'reach':
                follows = edit(('DeleteAccess, ShareAll, 0,\n    OpenExisting, OpenReparsePoint, 0)', 'DeleteAccess, ShareAll, 0,\n    OpenExisting, 0, 0)'))
                reach(tmp, build(tmp, 'fixed', GOOD), build(tmp, 'main', MAIN), build(tmp, 'follows', follows), env, project, home / '.molt')
            else: broken(tmp, env, project, home)
        server.shutdown()
print('DONE')
