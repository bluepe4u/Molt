"""Check real X11 text and shortcut routing on a stock Molt release in Xvfb."""
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time


def xdo(*args):
    return sp.check_output(['xdotool', *args], text=True, timeout=5).strip()


def visible_window(client, seconds=30):
    """Wait for the first visible window. If none appears, say what the client was doing."""
    start = time.monotonic()
    search = ['xdotool', 'search', '--onlyvisible']
    while time.monotonic() - start < seconds:
        if client.poll() is not None:
            raise RuntimeError(f'Molt exited with code {client.returncode} before showing a window')
        found = sp.run([*search, '--pid', str(client.pid)], text=True, capture_output=True, timeout=5)
        if found.stdout.strip():
            (wid,) = found.stdout.split()
            print(f'Window visible after {time.monotonic() - start:.1f}s', flush=True)
            return wid
        time.sleep(0.2)
    threads = []
    for task in sorted(Path(f'/proc/{client.pid}/task').iterdir()):
        try:
            state = (task / 'stat').read_text().rsplit(')', 1)[1].split()[0]
            threads.append(f"{(task / 'comm').read_text().strip()} {state} {(task / 'wchan').read_text()}")
        except OSError:  # The thread ended while being read.
            continue
    hidden = sp.run(['xdotool', 'search', '--pid', str(client.pid)], text=True, capture_output=True, timeout=5)
    others = sp.run([*search, '--name', '.'], text=True, capture_output=True, timeout=5)
    raise RuntimeError(
        f'No visible window after {seconds}s, Molt still running\n'
        f'Threads (name, state, kernel wait): {threads}\n'
        f'Molt windows including hidden: {hidden.stdout.split()} {hidden.stderr.strip()}\n'
        f'Named visible windows: {others.stdout.split()} {others.stderr.strip()}')


def accessible(pid):
    # Signed-candidate runs have their own session bus, display and AT-SPI registry.
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi, GLib

    def descendants(node):
        for i in range(node.get_child_count()):
            child = node.get_child_at_index(i)
            if child is not None:
                yield child
                yield from descendants(child)

    Atspi.init()
    desktop = Atspi.get_desktop(0)
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        ctx = GLib.MainContext.default()
        while ctx.pending():
            ctx.iteration(False)
        for i in range(desktop.get_child_count()):
            app = desktop.get_child_at_index(i)
            if app is None or app.get_process_id() != pid:
                continue
            names = {(n.get_name(), n.get_role()) for n in descendants(app)}
            if any(name == 'Message' for name, _ in names) and all(
                    (name, Atspi.Role.PUSH_BUTTON) in names
                    for name in ('Set up models', 'Explore files', 'Not now')):
                print('PASS AT-SPI: Message and first-run buttons')
                return
        time.sleep(0.2)
    raise RuntimeError('Missing first-run controls on the AT-SPI bus')


if os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted' or os.environ.get('GITHUB_ACTIONS') != 'true':
    raise SystemExit('Only on a temporary hosted display')

with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp) / 'empty'
    project.mkdir()
    env = dict(os.environ, HOME=tmp, MOLT_REDUCED_MOTION='1')
    binary = Path(sys.argv[1] if len(sys.argv) > 1 else 'target/release/molt').resolve()
    check_access = '--atspi' in sys.argv[2:]
    if check_access:
        sp.run(['gdbus', 'call', '--session', '--dest', 'org.a11y.Bus', '--object-path',
                '/org/a11y/bus', '--method', 'org.freedesktop.DBus.Properties.Set',
                'org.a11y.Status', 'IsEnabled', '<true>'], check=True, timeout=10)
    client = sp.Popen([binary, project], cwd=project, env=env)
    try:
        wid = visible_window(client)
        time.sleep(3)  # Let the first frames settle before typing.
        if check_access:
            accessible(client.pid)
        xdo('windowfocus', '--sync', wid)
        assert xdo('getwindowfocus') == wid
        xdo('type', '--delay', '90', 'draftmarker')
        time.sleep(1)
        xdo('key', 'ctrl+3')
        time.sleep(1)
        xdo('type', '--delay', '90', 'privatemarker')
        time.sleep(1)
        assert xdo('getwindowfocus') == wid
        xdo('key', 'alt+F4')
        assert client.wait(timeout=10) == 0
        saved = json.loads((Path(tmp) / '.molt/sessions.json').read_text())['data']
        assert saved['chats'][saved['active']]['draft'] == 'draftmarker'
        assert 'privatemarker' not in json.dumps(saved)
        assert not list(project.iterdir())
        print('PASS: X11 typing, Ctrl+3 draft isolation, native window close and persisted draft')
    finally:
        if client.poll() is None:
            client.terminate()
            client.wait(timeout=5)
