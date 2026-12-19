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


if os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted' or os.environ.get('GITHUB_ACTIONS') != 'true':
    raise SystemExit('Only on a temporary hosted display')

with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp) / 'empty'
    project.mkdir()
    env = dict(os.environ, HOME=tmp, MOLT_REDUCED_MOTION='1')
    binary = Path(sys.argv[1] if len(sys.argv) > 1 else 'target/release/molt').resolve()
    client = sp.Popen([binary, project], cwd=project, env=env)
    try:
        time.sleep(4)
        (wid,) = xdo('search', '--onlyvisible', '--pid', str(client.pid)).split()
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
