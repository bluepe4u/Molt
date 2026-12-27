#!/usr/bin/env python3
"""Rehearse the 0.7 → 0.8 profile upgrade and rollback on Linux.

Fetch origin/main first. With no arguments, build both commits in a temporary
directory. To reuse trusted binaries, pass OLD NEW, each beside its own
build.json (version, commit, dirty, lock_sha256 and executable_sha256 as in
scripts/package.py). Neither version embeds its Git revision. Use build
records from a trusted builder. The checks detect mismatched files.
"""
import argparse
from contextlib import contextmanager
import copy
import ctypes
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tarfile
import tempfile
import threading
import time
import tomllib
import uuid


ROOT = Path(__file__).resolve().parents[1]
OLD = '6a0186a5806d2360d802e4a1b87a9b0d77ee496a'


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def git(*args):
    return sp.check_output(['git', *args], cwd=ROOT)


def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def program(tmp, revision, version, supplied):
    manifest = tomllib.loads(git('show', f'{revision}:Cargo.toml').decode())
    require(manifest['package']['version'] == version, f'Expected {version} at {revision}')
    if supplied:
        binary = supplied.resolve(strict=True)
        info = binary.with_name('build.json')
        require(info.is_file(), f'Missing build record {info} for {binary}')
        record = json.loads(info.read_bytes())
        require(record['version'] == version and record['commit'] == revision
                and record['dirty'] is False
                and record['lock_sha256'] == hashlib.sha256(git('show', f'{revision}:Cargo.lock')).hexdigest()
                and record['executable_sha256'] == digest(binary),
                f'{binary} does not match a clean build of {revision}')
        print(f'Molt {version}  {revision}', flush=True)
        return binary

    print(f'Molt {version}  {revision}', flush=True)
    source = tmp / version
    source.mkdir()
    with tempfile.TemporaryFile(dir=tmp) as archive:
        sp.run(['git', 'archive', revision], cwd=ROOT, stdout=archive, check=True)
        archive.seek(0)
        with tarfile.open(fileobj=archive) as tree:
            tree.extractall(source, filter='data')
    # Share dependency builds, but keep each executable before Cargo replaces it.
    target = tmp / 'target'
    sp.run(['cargo', 'build', '--quiet', '--locked', '--target-dir', target, '--config',
            'profile.dev.debug=0'], cwd=source, check=True)
    return (target / 'debug/molt').rename(source / 'molt')


MODEL = dict(provider='Ollama', id='molt-upgrade', effort='auto', ultracode=False)
FINISH = "echo done >> ../finished; printf 'café'"
WAIT = 'echo started >> ../waiting'
# Leave a blocked Bash builtin, not a sleeping grandchild. The test releases
# it through the FIFO after killing Molt. The first write detects any replay.
RUN = 'echo started >> ../running; read -t 60 line <> ../gate; echo ended >> ../running'
OUTPUT = 'exit status: 0\ncafé'
ANSWER = 'Finished ✓'
IDLE_QUIET = 'Idle quiet'


def prepare(project, light):
    def chat(title, draft='', policy='Ask', **flags):
        return dict(title=title, draft=draft, updated=int(time.time()),
                    elapsed=dict(secs=0, nanos=0), unread=False,
                    pinned=False, archived=False, trashed=False,
                    session=dict(model=MODEL, policy=policy, cwd=str(project),
                                 history=[], memory=None, usage={}, limits=[],
                                 meter=dict(calls=0, tokens=0, context=0, elapsed_s=0),
                                 **{'from': 0})) | flags

    other = MODEL | {'id': 'other-model'}
    prefs = dict(light=light, font=17, reduced=True, compact=True, budget=12000,
                 plan=True, model=MODEL, favorites=[other, MODEL], recent=[MODEL, other])
    ten_days_ago = int(time.time()) - 10 * 86400
    chats = [chat('Finished', 'finish'), chat('Waiting', 'wait'), chat('Running', 'run'),
             chat('Pinned 日本語', 'Brouillon — à demain\n二行目', pinned=True),
             chat('Plan', 'draft in Plan', 'Plan'), chat('Archived', 'archive', archived=True),
             chat('Trash', 'discarded', archived=True, trashed=True),
             chat(IDLE_QUIET, updated=ten_days_ago),
             chat('Idle pinned', pinned=True, updated=ten_days_ago),
             chat('Idle draft', 'À reprendre', updated=ten_days_ago)]
    for saved in chats[3:]:
        saved['session']['history'] = [dict(role='user', text=f"{saved['title']}?"),
                                       dict(role='assistant', text='Déjà vu.')]
    return dict(active=0, chats=chats, prefs=prefs)


class Ollama(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        size = int(self.headers.get('Content-Length', 0))
        if not self.server.expected or not 0 < size <= 2_000_000:
            self.send_error(400)
            return
        request = json.loads(self.rfile.read(size))
        last = request['messages'][-2]  # final message is Molt runtime data
        if (self.path != '/api/chat' or request['model'] != MODEL['id']
                or self.server.expected[0][0] != last['content']):
            self.send_error(400)
            return
        _, command = self.server.expected.pop(0)
        message = dict(role='assistant', content=ANSWER)
        if command:
            function = dict(name='shell', arguments=dict(command=command, timeout_s=90))
            message.update(content='', tool_calls=[dict(function=function)])
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(dict(done=True, done_reason='stop', message=message)).encode())


class Listener(HTTPServer):
    calls = 0
    expected = ()

    def get_request(self):
        sock, addr = super().get_request()
        self.calls += 1  # also count unexpected requests, even malformed ones
        sock.settimeout(5)
        return sock, addr


def until(what, check, timeout=15):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        result = check()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(f'Timed out waiting for {what}')


def xdo(*args):
    return sp.check_output(['xdotool', *args], text=True, timeout=5).strip()


def click(wid, x, y):
    xdo('mousemove', '--window', wid, str(x), str(y), 'click', '1')
    time.sleep(0.35)


def select(title):
    xdo('key', 'ctrl+k')
    time.sleep(0.35)
    xdo('type', '--delay', '60', title)
    time.sleep(0.2)
    xdo('key', 'Return')
    time.sleep(0.35)


def read(path):
    snapshot = json.loads(path.read_bytes())
    require(snapshot['schema'] == 1, 'Unexpected schema')
    return snapshot['data']


def display_env(home):
    # Both Molt and Openbox need the X11 search paths, never the caller's
    # XDG_*_HOME directories, desktop bus or provider variables.
    require(home.is_dir() and not home.samefile(Path.home()), 'Refusing real HOME')
    env = {k: os.environ[k] for k in ('PATH', 'LD_LIBRARY_PATH', 'DISPLAY', 'XAUTHORITY',
                                      'XDG_DATA_DIRS', 'XDG_CONFIG_DIRS') if k in os.environ}
    env.update(HOME=str(home), TMPDIR=str(home), XDG_RUNTIME_DIR=str(home),
               DBUS_SESSION_BUS_ADDRESS='unix:path=' + str(home / 'no-bus'),
               LANG='C.UTF-8')
    return env


@contextmanager
def window(binary, home, project):
    env = display_env(home)
    env.update(LIBGL_ALWAYS_SOFTWARE='1', WINIT_X11_SCALE_FACTOR='1')
    client = sp.Popen([binary, project], cwd=project, env=env)
    try:
        def visible():
            require(client.poll() is None, f'Molt exited with {client.returncode}')
            found = sp.run(['xdotool', 'search', '--onlyvisible', '--pid', str(client.pid)],
                           capture_output=True, text=True, timeout=5)
            return found.stdout.strip()

        wid = until('Molt window', visible, 30)
        xdo('windowmove', wid, '0', '0', 'windowsize', wid, '1280', '840', 'windowfocus', wid)
        xdo('mousemove', '1150', '320')
        time.sleep(1)
        yield wid, client
    finally:
        if client.poll() is None:
            client.kill()
        client.wait(timeout=10)


def pixels(wid, crop):
    return sp.check_output(['import', '-window', wid, '-crop', crop, '-depth', '8', 'rgb:-'],
                           timeout=5)


def theme(wid, light):
    # Sample the unobstructed conversation canvas, never a saved 0.8 theme field.
    def background():
        color = pixels(wid, '1x1+1190+400').hex()
        return color if color in ('fdfcf9', '0f0f11') else None

    color = until('painted conversation canvas', background)
    require(color == ('fdfcf9' if light else '0f0f11'), f'Wrong window background #{color}')
    return color


def submit(wid, light):
    xdo('key', 'Return')
    # 0.7's coral Run once button at 1280x840. Wait for the real review,
    # including the one we will leave unanswered.
    color = 'ff795e' if light else 'ff917a'
    until('Run once', lambda: pixels(wid, '1x1+1048+765').hex() == color)


def exercise(old, home, project, path, server, light):
    base = project.parent
    running = base / 'running'
    gate = base / 'gate'
    os.mkfifo(gate)
    server.expected = [('finish', FINISH), (OUTPUT, None), ('wait', WAIT), ('run', RUN)]
    with window(old, home, project) as (wid, app):
        color = theme(wid, light)
        submit(wid, light)
        click(wid, 1088, 765)
        until('completed turn', lambda: read(path)['chats'][0]['session']['history'][-1:]
              == [dict(role='assistant', text=ANSWER)])
        # 0.7 resets Inspect on load. Choose it in the live chat before saving.
        click(wid, 526, 770)
        click(wid, 550, 627)
        until('Inspect', lambda: read(path)['chats'][0]['session']['policy'] == 'Inspect')
        select('waiting')
        submit(wid, light)
        select('running')
        submit(wid, light)
        try:
            click(wid, 1088, 765)
            until('shell start', lambda: running.exists() and running.read_text() == 'started\n')
            until('autosave during execution', lambda: read(path)['chats'][2]['session']
                  ['history'][-1:] == [dict(role='command', text=RUN)])
            require(app.poll() is None and running.read_text() == 'started\n',
                    '0.7 or its shell exited before the crash')
            app.kill()
            app.wait(timeout=5)
        finally:
            # Open read/write so cleanup cannot block if the worker already exited.
            with open(gate, 'r+b', buffering=0) as pipe:
                pipe.write(b'stop\n')
        until('test shell exit', lambda: running.read_text() == 'started\nended\n')
        gate.unlink()  # A replay must not block on the FIFO.
    require(not server.expected, 'Missing Ollama request')
    return color


def has_accent(rgb):
    return any(red - green > 45 for red, green in zip(rgb[::3], rgb[1::3]))


def check_live(wid, policy):
    # Beside Needs you, the left part of "All clear" is blank when a
    # review count replaces it. None of these chats should be unread.
    label = pixels(wid, '26x16+201+229')
    require(max(label) - min(label) > 50, 'Needs you is not clear')

    # Auto and Full access would both serialize as Ask on exit. Check the
    # live shield too. Manual is neutral, all other modes use the accent.
    chip = pixels(wid, '100x20+500+760')
    require(max(chip) - min(chip) > 50, 'Missing approval mode')
    if policy == 'Plan':
        # Only Chat only warns that the old visible messages won't be sent.
        warning = pixels(wid, '300x20+392+190')
        require(has_accent(chip) and has_accent(warning),
                'Expected Chat only and its fresh-start warning')
    else:
        require(not has_accent(chip), f'{policy} did not open in Manual')


def reopen(binary, home, project, light, policy=None, *, observe_seconds=0):
    path = home / '.molt/sessions.json'
    # Keep the inode alive to distinguish a genuine atomic save from a temporary
    # non-saving window that left the input file untouched.
    with path.open('rb') as original, window(binary, home, project) as (wid, app):
        theme(wid, light)
        if observe_seconds:
            # Catch delayed work after startup before checking the live state and markers.
            time.sleep(observe_seconds)
            require(app.poll() is None, 'Molt exited during the startup observation')
        if policy:
            check_live(wid, policy)
        xdo('key', 'alt+F4')
        require(app.wait(timeout=15) == 0, 'Molt did not exit cleanly')
        require(not os.path.samestat(os.fstat(original.fileno()), path.stat()),
                'Molt did not save sessions.json')
    return read(path)


def match(expected, actual, field):
    """Require every original field and exact list contents. Allow new schema-1 fields."""
    if isinstance(expected, dict):
        for key, value in expected.items():
            require(key in actual, f'Missing {field}.{key}')
            match(value, actual[key], f'{field}.{key}')
    elif isinstance(expected, list):
        require(len(expected) == len(actual), f'Wrong length for {field}')
        for i, value in enumerate(expected):
            match(value, actual[i], f'{field}[{i}]')
    else:
        require(type(actual) is type(expected) and actual == expected,
                f'{field} expected {expected!r}, got {actual!r}')


def check_fixture(prepared, saved):
    # 0.7 does not serialize pending proposals. The unanswered turn ends at
    # the user message, the running one at the approved script without output.
    match(prepared['prefs'], saved['prefs'], '0.7 preferences')
    require(saved['active'] == 2 and len(saved['chats']) == len(prepared['chats']),
            'Unexpected 0.7 chat selection or count')
    turns = [
        [('user', 'finish'), ('command', FINISH), ('output', OUTPUT), ('assistant', ANSWER)],
        [('user', 'wait')],
        [('user', 'run'), ('command', RUN)],
    ]
    for i, (seed, chat) in enumerate(zip(prepared['chats'], saved['chats'])):
        for key in ('title', 'pinned', 'archived', 'trashed', 'unread'):
            match(seed[key], chat[key], f'0.7 chat {i} {key}')
        match('' if i < 3 else seed['draft'], chat['draft'], f'0.7 draft {i}')
        session = chat['session']
        match('Inspect' if i == 0 else seed['session']['policy'], session['policy'], '0.7 mode')
        entries = seed['session']['history']
        if i < len(turns):
            entries = [dict(role=r, text=t) for r, t in turns[i]]
        else:
            match(seed['updated'], chat['updated'], f'0.7 updated {i}')
        match(entries, session['history'], f'0.7 history {i}')
        calls = [2, 1, 1][i] if i < len(turns) else 0
        match(calls, session['meter']['calls'], f'0.7 model calls {i}')


def check_upgrade(before, after):
    expected = copy.deepcopy(before)
    prefs = expected['prefs']
    del prefs['light']
    prefs.update(start_chat_only=prefs.pop('plan'), start_plan=False, share_reads=False,
                 settle_days=3, idle_note='Show')  # unread, so it must survive the restart too
    for chat in expected['chats']:
        # Only the quiet ten-day-old chat auto-settles. The pin and draft protect the others.
        if chat['title'] == IDLE_QUIET:
            chat['archived'] = True
        session = chat['session']
        # Manual still serializes as Ask. Old drafts stay in the project
        # composer, including in Plan chats now opening in Chat only.
        session['policy'] = {'Ask': 'Ask', 'Inspect': 'Ask', 'Plan': 'ChatOnly'}[session['policy']]
        chat['chat_only_draft'] = ''
    match(expected, after, '0.8')
    ids = set()
    for chat in after['chats']:
        ident = uuid.UUID(chat['id'])
        require(ident.int and ident not in ids, 'Missing or duplicate chat identity')
        ids.add(ident)
        session = chat['session']
        require(not session.get('chat_only_entries'), 'Old history became a Chat only exchange')
        for record in (chat, session):
            require(not record.keys() & {'pending', 'review', 'judging', 'consent', 'full_access_call'},
                    f"Restored authority in {chat['title']}")


def tree(root):
    return {p.relative_to(root): (p.stat().st_mode, p.stat().st_mtime_ns,
                                  digest(p) if p.is_file() else None)
            for p in root.rglob('*')}


def trial(base, old, new, server, light):
    name = 'light' if light else 'dark'
    home = base / 'home'
    project = base / 'my project'
    home.mkdir(mode=0o700)
    project.mkdir()
    (project / 'example.txt').write_text('untouched\n')
    initial = tree(project), project.stat().st_mtime_ns
    profile = home / '.molt'
    profile.mkdir(mode=0o700)
    path = profile / 'sessions.json'
    prepared = prepare(project, light)
    path.write_text(json.dumps(dict(schema=1, data=prepared)))
    # A second file makes restoring only sessions.json insufficient.
    (profile / 'note.txt').write_text(f'backup {name}\n')
    calls = server.calls
    color = exercise(old, home, project, path, server, light)
    before = read(path)
    check_fixture(prepared, before)
    backup = base / 'backup'
    original = tree(profile)
    shutil.copytree(profile, backup)

    def quiet():
        require(server.calls == calls + 4, 'Unexpected Ollama request')
        require(not (base / 'waiting').exists(), 'Waiting command ran')
        require((base / 'running').read_text() == 'started\nended\n', 'Running command resumed')
        require((base / 'finished').read_text() == 'done\n', 'Completed command repeated')
        require((tree(project), project.stat().st_mtime_ns) == initial, 'Project changed')
        require(tree(backup) == original, 'Backup changed')

    quiet()
    print(f'{name}: 0.7 #{color}, finished turn, killed during review and execution, backed up',
          flush=True)
    first = reopen(new, home, project, light, 'Ask', observe_seconds=10)
    quiet()
    check_upgrade(before, first)
    second = reopen(new, home, project, light, 'Ask')
    quiet()
    check_upgrade(before, second)
    require(first == second, '0.8 snapshot changed on restart')

    # Probe the other live shields from disposable copies of the 0.7 save.
    # Change only the active index, so even Trash can be checked without
    # restoring a chat or touching the profile under test.
    probe = base / 'probe'
    probe.mkdir(mode=0o700)
    (probe / '.molt').mkdir()
    for i, chat in enumerate(before['chats']):
        if i != before['active']:
            data = before | {'active': i}
            (probe / '.molt/sessions.json').write_text(json.dumps(dict(schema=1, data=data)))
            seen = reopen(new, probe, project, light, chat['session']['policy'])
            require(seen['active'] == i and seen['chats'][i]['title'] == chat['title'],
                    f'Wrong chat for approval check {i}')
            quiet()
    print(f"{name}: 0.8 upgrade and restart passed, {len(before['chats'])} chats, "
          'only the idle quiet chat settled and its note is due, settings, theme, Manual/Chat only, '
          'sharing off, no resumed work', flush=True)

    require(path.read_bytes() != (backup / path.name).read_bytes(), 'No 0.8 changes saved')
    profile.rename(base / 'upgraded')
    shutil.copytree(backup, profile)
    require(tree(profile) == original, 'Wrong backup restored')
    restored = reopen(old, home, project, light)
    quiet()
    expected = copy.deepcopy(before)
    expected['chats'][0]['session']['policy'] = 'Ask'  # 0.7 itself resets Inspect
    require(restored == expected, '0.7 rollback changed chats or preferences')
    print(f'{name}: 0.7 rollback passed, backup unchanged', flush=True)


def private_display():
    # Adopt and reap the orphaned test shells and Xvfb, including in containers
    # whose PID 1 doesn't collect zombies. This parent starts only xvfb-run.
    pr_set_child_subreaper = 36
    require(ctypes.CDLL(None).prctl(pr_set_child_subreaper, 1, 0, 0, 0) == 0,
            'Unable to adopt the test shell after the crash')
    with tempfile.TemporaryDirectory(prefix='molt-display-') as tmp:
        # Own the authority file. Some xvfb-run versions race Xvfb on
        # directory removal and exit before terminating their display.
        auth = Path(tmp) / 'Xauthority'
        auth.touch(mode=0o600)
        result = sp.run(['xvfb-run', '-a', '-f', auth, '-s', '-noreset -screen 0 1360x920x24',
                         sys.executable, *sys.argv],
                        env=dict(os.environ, MOLT_UPGRADE_XVFB=str(auth), TMPDIR=tmp))
        try:
            while True:
                os.wait()
        except ChildProcessError:
            return result.returncode


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('old', type=Path, nargs='?')
    parser.add_argument('new', type=Path, nargs='?')
    args = parser.parse_args()
    if bool(args.old) != bool(args.new):
        parser.error('supply both programs or neither')
    auth = os.environ.get('MOLT_UPGRADE_XVFB')
    if not auth:
        sys.exit(private_display())
    require(os.environ.get('XAUTHORITY') == auth, 'Expected a private display')
    started = time.monotonic()
    current = git('rev-parse', 'origin/main^{commit}').decode().strip()
    try:
        server = Listener(('127.0.0.1', 11434), Ollama)
    except OSError as e:
        raise SystemExit(f'Cannot reserve 127.0.0.1:11434 for fake Ollama: {e}') from e
    with server, tempfile.TemporaryDirectory(prefix='molt-upgrade-') as directory:
        tmp = Path(directory)
        old = program(tmp, OLD, '0.7.0', args.old)
        new = program(tmp, current, '0.8.0', args.new)
        print('Prepared: titles, drafts, sample history, pin/archive/Trash, three ten-day-old chats, '
              'Ask, Plan and settings. '
              'Window: Inspect and three turns with a loopback Ollama fixture.', flush=True)
        wm = sp.Popen(['openbox'], env=display_env(tmp), stdout=sp.DEVNULL)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            time.sleep(1)
            require(wm.poll() is None, 'Openbox failed')
            for light in (False, True):
                with tempfile.TemporaryDirectory(dir=tmp) as base:
                    trial(Path(base), old, new, server, light)
        finally:
            server.shutdown()
            thread.join()
            wm.terminate()
            wm.wait(timeout=5)
    print(f'PASS in {time.monotonic() - started:.1f}s')


if __name__ == '__main__':
    main()
