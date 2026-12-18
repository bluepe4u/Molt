"""Launch an idle release in an empty directory and observe both desktop process trees."""
import os
import statistics
import subprocess
import tempfile
import time
from pathlib import Path


def cpu_seconds(value):
    total = 0.0
    for part in value.split(':'):
        total = total * 60 + float(part)
    return total


def snapshot(molt):
    rows = subprocess.check_output(['ps', '-axo', 'pid=,ppid=,rss=,time=,%cpu=,comm='], text=True)
    processes = {}
    roots = {'Molt': {molt}, 'Freehand': set()}
    for row in rows.splitlines():
        pid, parent, rss, cpu, pct, name = row.strip().split(None, 5)
        processes[int(pid)] = (int(parent), int(rss), cpu_seconds(cpu), float(pct))
        # Include the detached service as well as the main Electron process.
        if name.startswith('/Applications/Freehand.app/Contents/'):
            roots['Freehand'].add(int(pid))
    for app, group in roots.items():
        if not group or not group.issubset(processes):
            raise RuntimeError(f'{app} is not running')
        while True:
            children = {p for p, (parent, *_) in processes.items()
                        if parent in group and p != os.getpid()}
            if children <= group:
                break
            group.update(children)
        yield app, {p: processes[p][1:] for p in group}


def measure(client):
    samples = {'Molt': [], 'Freehand': []}
    start = time.monotonic()
    for i in range(31):
        time.sleep(max(0, start + i - time.monotonic()))
        if client.poll() is not None:
            raise RuntimeError(f'Molt exited during measurement ({client.returncode})')
        for app, group in snapshot(client.pid):
            samples[app].append(group)
            print(i, app, group, flush=True)
    elapsed = time.monotonic() - start
    for app, groups in samples.items():
        if any(rss == 0 for g in groups for rss, _, _ in g.values()):
            print(app, 'zero RSS; invalid sample')
            continue
        if any(g.keys() != groups[0].keys() for g in groups):
            print(app, 'process set changed; repeat with stable windows')
            continue
        rss = [sum(r for r, _, _ in g.values()) / 1024 for g in groups]
        pct = statistics.mean(sum(c for _, _, c in g.values()) for g in groups)
        if any(g[p][1] < prev[p][1] for prev, g in zip(groups, groups[1:]) for p in g):
            print(app, 'CPU time decreased; invalid sample')
            continue
        cpu = sum(groups[-1][p][1] - groups[0][p][1] for p in groups[0])
        print(f'{app}: {len(groups[0])} PID(s), {elapsed:.2f} s, '
              f'{statistics.mean(rss):.2f} MiB mean RSS, {max(rss):.2f} MiB peak, '
              f'{pct:.3f}% mean ps %cpu, {cpu:.2f} CPU seconds ({100 * cpu / elapsed:.3f}% of one core)')


if __name__ == '__main__':
    binary = Path(__file__).resolve().parents[1] / 'target/release/molt'
    print(f'Molt executable: {binary.stat().st_size:,} bytes')
    with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory() as home, \
            subprocess.Popen([binary, folder], env=dict(os.environ, HOME=home)) as client:
        try:
            time.sleep(8)
            measure(client)
        finally:
            client.terminate()
