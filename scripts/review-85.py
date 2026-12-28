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
    writable(APP); shutil.rmtree(APP, ignore_errors=True)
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
    both = (('fixed', fixed), ('main', main))
    for name, b in both:
        for ro in (True, False):
            with scenario(f'{name}: the person\'s files inside the program folder, molt.exe read-only {ro}'):
                APP.mkdir(parents=True); mine = person(APP); install(b)
                if ro: os.chmod(APP / EXE, stat.S_IREAD)
                print('exit', silent(), '|', kept(mine, APP), '|', left())
    for name, b in both:
        with scenario(f'{name}: installed into a folder that holds .molt, molt.exe read-only'):
            home = tmp / f'person-{name}'; home.mkdir(); mine = person(home); install(b, f'/DIR={home}')
            os.chmod(home / EXE, stat.S_IREAD)
            print('exit', silent(home), '|', kept(mine, home), '|', left(home))
    for name, b in (*both, ('fix that follows links', follows)):
        for mark in ('nothing', 'target', 'link', 'both'):
            with scenario(f'{name}: molt.exe is a link to the person\'s file, read-only: {mark}'):
                keep = Path(tempfile.mkdtemp(dir=tmp)); (keep / 'chats.json').write_text('person'); install(b)
                (APP / EXE).unlink(); os.symlink(keep / 'chats.json', APP / EXE)
                if mark in ('target', 'both'): os.chmod(keep / 'chats.json', stat.S_IREAD)
                if mark in ('link', 'both'): sp.run(['attrib', '+R', APP / EXE, '/L'], check=True)
                mine = files(keep); print('before', files(APP)[EXE], mine)
                print('exit', silent(), '|', kept(mine, keep), '|', left())
    for name, b in both:
        with scenario(f'{name}: molt.exe is a second name (hard link) of the person\'s read-only file'):
            keep = Path(tempfile.mkdtemp(dir=tmp)); (keep / 'chats.json').write_text('person'); install(b)
            (APP / EXE).unlink(); os.link(keep / 'chats.json', APP / EXE); os.chmod(keep / 'chats.json', stat.S_IREAD)
            mine = files(keep); print('exit', silent(), '|', kept(mine, keep), '|', left())
        with scenario(f'{name}: molt.exe is a folder with the person\'s file'):
            install(b); (APP / EXE).unlink(); (APP / EXE).mkdir(); (APP / EXE / 'x.txt').write_text('person')
            mine = {k: v for k, v in files(APP).items() if k.startswith(EXE)}
            print('exit', silent(), '|', kept(mine, APP), '|', left())
        with scenario(f'{name}: program folder moved, a junction in its place, read-only'):
            install(b); away = Path(tempfile.mkdtemp(dir=tmp)) / 'moved'; shutil.move(APP, away)
            _winapi.CreateJunction(str(away), str(APP)); (away / 'mine.txt').write_text('person'); os.chmod(away / EXE, stat.S_IREAD)
            print('exit', silent(), '|', left(), '| moved folder', sorted(files(away)))
        with scenario(f'{name}: another copy of Molt is open, the installed one is not'):
            install(b); other = Path(tempfile.mkdtemp(dir=tmp)) / 'portable'; other.mkdir(); shutil.copyfile(APP / EXE, other / EXE)
            with t.window(other, project, env) as client:
                print('exit', silent(), '| copy still open', client.poll() is None, '| copy there', (other / EXE).exists(), '|', left())
        for sharing in (1, 3, 5, 7):
            with scenario(f'{name}: read-only and held, sharing {sharing}'):
                install(b); before = files(APP); os.chmod(APP / EXE, stat.S_IREAD); marked = files(APP)
                with t.held_program(APP / EXE, sharing): print('exit', silent(), '|', 'unchanged' if files(APP) == marked else 'changed', '|', left())
        with scenario(f'{name}: Windows permission to delete is missing'):
            install(b); before = files(APP); me = os.environ['USERNAME']
            sp.run(['icacls', APP / EXE, '/deny', f'{me}:(D)'], check=True, capture_output=True)
            sp.run(['icacls', APP, '/deny', f'{me}:(DC)'], check=True, capture_output=True)
            try: print('exit', silent(), '|', 'unchanged' if files(APP) == before else 'changed', '|', left())
            finally:
                sp.run(['icacls', APP, '/remove:d', me], capture_output=True); sp.run(['icacls', APP / EXE, '/remove:d', me], capture_output=True)
            if (APP / 'unins000.exe').exists(): print('after the permission is back: exit', silent(), '|', left())
        with scenario(f'{name}: only a text file is held, Molt closed'):
            install(b)
            with t.held_program(APP / 'docs/LICENSE', 1): print('exit', silent(), '|', left())

    for name, b in both:
        with scenario(f'{name}: the commands Windows itself runs, Molt open with chats'):
            install(b); quiet, normal = value('QuietUninstallString'), value('UninstallString'); print(quiet, '|', normal)
            (profile / 'sessions.json').write_text(json.dumps(dict(schema=1, data=t.prepare(project))), encoding='utf-8')
            saved = t.open_and_save(APP, project, env); before = files(APP)
            with t.window(APP, project, env) as client:
                code = sp.run(quiet, timeout=120).returncode; time.sleep(3)
                print('quiet: exit', code, '| Molt open', client.poll() is None, '|', left())
                if name == 'fixed':
                    p = sp.Popen(normal)
                    t.button(p, 'Yes', t.CONFIRM_REMOVE); t.button(p, 'Retry', t.REMOVE_BUSY, click=False)
                    look(tmp, 'refused'); t.button(p, 'Cancel', t.REMOVE_BUSY)
                    print('visible: exit', p.wait(timeout=60), '| Molt open', client.poll() is None)
            if name == 'fixed':
                print('after closing Molt:', 'program folder unchanged' if files(APP) == before else 'CHANGED', '|', left())
                print('Molt still opens, saves and keeps its data:', t.open_and_save(APP, project, env) == saved)
                install(b); print('installing over it works:', t.open_and_save(APP, project, env) == saved)
                mine = files(profile); p = sp.Popen(normal); t.button(p, 'Yes', t.CONFIRM_REMOVE); t.finish_visible_uninstall(APP, p)
                print('removed with Molt closed:', kept(mine, profile), '|', left())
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

def broken(tmp, env, project, home):
    # The 121-second wait looks for late changes. No variant makes one, so shorten it.
    real = time.sleep
    t.time = SimpleNamespace(sleep=lambda s: real(min(s, 3)), monotonic=time.monotonic)
    for n, (name, text) in enumerate(variants().items()):
        print(f'\n===== {name}', flush=True)
        try: b = build(tmp, f'v{n}', text)
        except Exception as e: print(f'RESULT {name}: DID NOT BUILD {e}', flush=True); continue
        profile = home / '.molt'; writable(profile)
        for p in profile.iterdir(): shutil.rmtree(p) if p.is_dir() else p.unlink()
        (profile / 'sessions.json').write_text(json.dumps(dict(schema=1, data=t.prepare(project))), encoding='utf-8')
        (profile / 'note.txt').write_text('keep me too\n')
        for part in (t.busy_uninstall, t.uninstall_file_cases):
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
