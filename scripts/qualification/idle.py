"""Matched release trials on a fresh macOS or Linux GitHub-hosted desktop only."""
import json
import os
import platform
import re
import statistics
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

from psutil import Process, NoSuchProcess, wait_procs, process_iter

MAC = sys.platform == 'darwin'
SIZE = (900, 640) if MAC else (1280, 840)
MOLT = Path('target/release/molt').resolve()
FREEHAND = Path(sys.argv[1]).resolve(strict=True)


def geometry(pid, size=SIZE):
    if MAC:
        rows = sp.check_output(['target/windows', str(pid)], text=True).splitlines()
        windows = [tuple(map(int, row.split()[1:3])) for row in rows]
    else:
        ids = sp.check_output(['xdotool', 'search', '--onlyvisible', '--pid', str(pid)], text=True)
        windows = []
        for wid in ids.split():
            row = sp.check_output(['xdotool', 'getwindowgeometry', '--shell', wid], text=True)
            windows.append(tuple(map(int, re.findall(r'(?:WIDTH|HEIGHT)=(\d+)', row))))
    print('Visible window sizes:', windows)
    if size not in windows:
        raise RuntimeError('No matched window')
    if not MAC:
        return ids.split()[windows.index(size)]


def tree(roots):
    members = set(roots)
    for root in roots:
        if not root.is_running():
            raise RuntimeError('Lost root')
        members.update(root.children(recursive=True))
    if len(roots) == 2:
        # Electron can detach helper processes. The reference has a dedicated
        # install directory and this runner does not host any other instance.
        install = FREEHAND.parents[1] if MAC else FREEHAND.parent
        for p in process_iter(['exe']):
            if p.info['exe'] and Path(p.info['exe']).is_relative_to(install) and p not in members:
                members.add(p)
                members.update(p.children(recursive=True))
    return members


def measure(app, client, roots, members, resize):
    kind = 'resize' if resize else 'idle'
    wid = geometry(client.pid)
    rss, previous = [], {}
    start = time.monotonic()
    for i in range(31):
        if resize and i:
            size = (900, 640) if i % 2 else SIZE
            sp.run(['xdotool', 'windowsize', wid, *map(str, size)], check=True, timeout=2)
        time.sleep(max(0, start + i - time.monotonic()))
        if resize and i and geometry(client.pid, size) != wid:
            raise RuntimeError('Window changed')
        if time.monotonic() > start + i + 0.2:
            raise RuntimeError('Missed sample')
        if tree(roots) != members or client.poll() is not None:
            raise RuntimeError('Process set changed')
        times = {p.pid: sum(p.cpu_times()[:2]) for p in members}
        sizes = {p.pid: p.memory_info().rss for p in members}
        if min(sizes.values()) <= 0 or any(times[p] < t for p, t in previous.items()):
            raise RuntimeError('Bad RSS or CPU counter')
        if not i:
            initial = times
        previous = times
        rss.append(sum(sizes.values()) / 2**20)
        print(i, 'rss_bytes', sizes, 'cpu_s', times)
    elapsed = time.monotonic() - start
    geometry(client.pid)
    cpu = sum(times[p] - t for p, t in initial.items())
    print(f'RESULT {kind} {app} n={len(members)} elapsed={elapsed:.3f}s mean={statistics.mean(rss):.2f}MiB '
          f'peak={max(rss):.2f}MiB cpu={cpu:.5f}s one_core={100*cpu/elapsed:.3f}%')


def trial(app, base, project):
    home = base / app
    home.mkdir()
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home / '.config'),
               XDG_CACHE_HOME=str(home / '.cache'), XDG_DATA_HOME=str(home / '.local/share'))
    args = [MOLT, project]
    if app == 'Freehand':
        profile = home / 'profile'
        profile.mkdir()
        (profile / 'state.json').write_text(json.dumps({
            'folder': str(project), 'bounds': {'width': SIZE[0], 'height': SIZE[1], 'x': 0, 'y': 30}}))
        env['FREEHAND_HOME'] = str(home / '.freehand')
        args = [FREEHAND, f'--user-data-dir={profile}']
    print('Starting', app)
    client = sp.Popen(args, cwd=project, env=env, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    roots = [Process(client.pid)]
    try:
        time.sleep(15)
        if client.poll() is not None:
            raise RuntimeError(f"{app} exited with {client.returncode}")
        if app == 'Freehand':
            state = json.loads((home / '.freehand/web.json').read_text())
            service = Process(state['pid'])
            if state['version'] != '0.1.5' or service.create_time() < roots[0].create_time() or 'freehand' not in service.name().lower():
                raise RuntimeError('Wrong detached service')
            roots.append(service)
        geometry(client.pid)
        members = tree(roots)
        print('Counted:', sorted((p.pid, p.name()) for p in members))
        if app == 'Freehand' and len(members) < 4:
            raise RuntimeError('Incomplete Electron group')
        measure(app, client, roots, members, resize=False)
        if not MAC:
            measure(app, client, roots, members, resize=True)
    finally:
        for p in roots:
            try:
                p.terminate()
            except NoSuchProcess:
                pass
        client.wait(timeout=10)
        if len(roots) > 1 and wait_procs(roots[1:], timeout=8)[1]:
            raise RuntimeError('Service did not stop')
        time.sleep(2)


if __name__ == '__main__':
    if os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted' or os.environ.get('GITHUB_ACTIONS') != 'true':
        sys.exit('Requires an isolated hosted runner')
    print(platform.platform(), 'Molt bytes', MOLT.stat().st_size)
    for order in [('Freehand', 'Molt'), ('Molt', 'Freehand')]:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp).resolve()
            project = base / 'empty'
            project.mkdir()
            for app in order:
                if list(project.iterdir()):
                    raise RuntimeError('Project not empty')
                trial(app, base, project)
