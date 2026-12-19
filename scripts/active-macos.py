"""Opt-in macOS native streaming workload. No paid account or installed models."""
import argparse
import ctypes as c
import hashlib
import json
import os
from pathlib import Path
import select
import shutil
import signal
import socket
import statistics
import subprocess as sp
import sys
import tempfile
import time
import urllib.request as http
from contextlib import contextmanager

from fixtures.model import ANSWER, gguf

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / 'scripts/fixtures'
TARGET = ROOT / 'target/active-fixture'
DIGEST = '6a6e9b2b468d26fbc9cb138407733e02f489eeaeb023b62fc96e138c5deaf3b7'


def build(folder, port):
    # No auto-send, arbitrary port or tracing knobs in the shipping binary.
    for name in ['src', 'assets', 'examples']:
        shutil.copytree(ROOT / name, folder / name)
    for name in ['Cargo.toml', 'Cargo.lock']:
        shutil.copy(ROOT / name, folder)
    shutil.copy(FIXTURES / 'active.rs', folder / 'src/active.rs')

    def patch(file, old, new):
        path = folder / file
        contents = path.read_text()
        if contents.count(old) != 1:
            raise RuntimeError(f'Expected one benchmark insertion point in {file}')
        path.write_text(contents.replace(old, new))

    patch('Cargo.toml', '[[bin]]\nname = "molt"', '[[bin]]\nname = "molt-active"')
    patch('src/main.rs', 'mod art;', 'mod active;\nmod art;')
    patch('src/main.rs', '1280., 840.', '900., 640.')
    patch('src/main.rs', 'Box::new(Molt::new(', 'Box::new(active::Driver::new(')
    # A compile-time environment dependency forces a new adapter build even
    # when a previous run left a newer library in the target directory.
    patch('src/provider/ollama.rs', '"http://127.0.0.1:11434/api/chat"',
          'concat!("http://127.0.0.1:", env!("MOLT_FIXTURE_PORT"), "/api/chat")')
    sp.run(['cargo', 'build', '--locked', '--offline', '--release', '--bin', 'molt-active',
            '--target-dir', TARGET], cwd=folder, check=True,
           env=dict(os.environ, MOLT_FIXTURE_PORT=str(port)))
    # The temporary binary must not be reused against a later occupant of this port.
    binary = (TARGET / 'release/molt-active').replace(folder / 'molt-active')
    image = binary.read_bytes()
    endpoint = f'http://127.0.0.1:{port}/api/chat'.encode()
    if endpoint not in image or b'127.0.0.1:11434/api/chat' in image:
        raise RuntimeError('Benchmark adapter isolation failed; refusing to launch')
    return binary


@contextmanager
def child(command, cwd, env, **kwargs):
    proc = sp.Popen(command, cwd=cwd, env=env, start_new_session=True, **kwargs)
    try:
        yield proc
    finally:
        if proc.poll() is None:
            os.killpg(proc.pid, signal.SIGTERM)
            try:
                proc.wait(timeout=8)
            except sp.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()


def install(server, port):
    data = gguf()
    if hashlib.sha256(data).hexdigest() != DIGEST:
        raise RuntimeError('Unexpected fixture digest')

    class NoRedirect(http.HTTPRedirectHandler):
        def redirect_request(self, *args):
            return None

    opener = http.build_opener(http.ProxyHandler({}), NoRedirect())

    def api(path, body=None):
        if server.poll() is not None:
            raise RuntimeError('Isolated Ollama stopped')
        req = http.Request(f'http://127.0.0.1:{port}/api/{path}', body,
                           {'Content-Type': 'application/json'})
        with opener.open(req, timeout=90 if path == 'version' else 15) as reply:
            return reply.read()

    for _ in range(100):
        try:
            version = json.loads(api('version'))['version']
            break
        except http.URLError:
            time.sleep(.1)
    else:
        raise RuntimeError('Isolated Ollama failed to start')
    # A different process could have won the bind race after the build.
    # Never post model data unless our own child owns the loopback listener.
    owner = sp.check_output(['/usr/sbin/lsof', '-nP', '-a', '-p', str(server.pid),
                             f'-iTCP@127.0.0.1:{port}', '-sTCP:LISTEN', '-t'], text=True)
    if owner.strip() != str(server.pid):
        raise RuntimeError('Benchmark server does not own the listener')
    print('Ollama', version, 'port:', port, 'model sha256:', DIGEST, flush=True)
    api('blobs/sha256:' + DIGEST, data)
    request = {'model': 'molt-fixture', 'files': {'model.gguf': 'sha256:' + DIGEST},
               'template': '{{ .Prompt }}\n', 'stream': False,
               'parameters': {'temperature': 0, 'seed': 7, 'num_predict': 80, 'num_ctx': 4096}}
    if json.loads(api('create', json.dumps(request).encode()))['status'] != 'success':
        raise RuntimeError('Model import failed')


# libproc's rusage_info_v2 (sys/resource.h). CPU counters are Mach ticks,
# including separate accumulated time for children reaped by their parent.
class Usage(c.Structure):
    _fields_ = [('uuid', c.c_ubyte * 16)] + [(name, c.c_uint64) for name in (
        'user', 'system', 'pkg_idle', 'interrupt', 'pageins', 'wired', 'resident', 'footprint',
        'start', 'exit', 'child_user', 'child_system', 'child_pkg_idle', 'child_interrupt',
        'child_pageins', 'child_elapsed', 'disk_read', 'disk_written')]

    def ticks(self):
        return self.user + self.system + self.child_user + self.child_system


def usage(pid):
    info = Usage()
    if lib.proc_pid_rusage(pid, 2, c.byref(info)) != 0:
        raise ProcessLookupError(pid)
    return info


def children(pid):
    buf = (c.c_int * 64)()
    n = lib.proc_listchildpids(pid, buf, c.sizeof(buf))
    if n < 0 or n >= len(buf):
        raise RuntimeError('Cannot enumerate benchmark children')
    return set(buf[:n])


def turn(app, server, warmup=False):
    # One resident runner after warmup. Include it exactly once; curl is
    # reaped by Molt before the terminal result so use its child CPU counters.
    runners = children(server.pid)
    if not warmup and (len(runners) != 1 or children(app.pid)):
        raise RuntimeError('Unexpected processes before turn')
    roots = {server.pid, app.pid} | runners
    before = {p: usage(p) for p in roots}
    clients = set()
    peak = samples = 0
    sampled_client = False
    started = time.monotonic()
    app.stdin.write(b'g')
    app.stdin.flush()
    while not select.select([app.stdout], [], [], .005)[0]:
        if time.monotonic() - started > 45:
            raise TimeoutError('Desktop turn timed out')
        if warmup:
            continue
        current = children(app.pid)
        clients.update(current)
        try:
            rss = sum(usage(p).resident for p in roots | current)
        except ProcessLookupError:
            continue  # curl exited during this sample
        sampled_client |= bool(current)
        peak = max(peak, rss)
        samples += 1
    line = app.stdout.readline()
    if not line:
        raise RuntimeError('Desktop exited without a result')
    after = {p: usage(p) for p in roots}
    result = json.loads(line)
    if result.pop('answer') != ANSWER or result['output'] != len(ANSWER)+1:
        raise RuntimeError(f'Unexpected model answer or token count: {result}')
    if warmup:
        return result
    if children(server.pid) != runners or len(clients) != 1 or children(app.pid) or not sampled_client:
        raise RuntimeError('Missing curl sample or changed server process set')
    if any(after[p].start != before[p].start or after[p].ticks() < before[p].ticks() for p in roots):
        raise RuntimeError('Counter reset or PID changed')
    if result['preview_us'] is None or result['preview_us'] >= result['wall_us']:
        raise RuntimeError('No preview observed before completion')
    if after[app.pid].child_user <= before[app.pid].child_user:
        raise RuntimeError('No reaped child CPU time recorded')
    ticks = sum(after[p].ticks()-before[p].ticks() for p in roots)
    result.update(cpu_ms=round(ticks * tick_ns / 1e6, 3), peak_mib=round(peak / 2**20, 2), samples=samples)
    return result


def main():
    ollama = shutil.which('ollama')
    if not ollama:
        raise SystemExit('Install Ollama before running the local benchmark')
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp).resolve()
        project = home / 'empty'
        project.mkdir()
        with socket.socket() as sock:
            sock.bind(('127.0.0.1', 0))
            port = sock.getsockname()[1]
            if port == 11434:
                raise RuntimeError('Refusing default Ollama port')
            binary = build(home, port)
        env = dict(PATH='/usr/bin:/bin', HOME=str(home), TMPDIR=tmp)
        service = dict(env, OLLAMA_MODELS=str(home / 'models'), OLLAMA_NO_CLOUD='1',
                       OLLAMA_HOST=f'127.0.0.1:{port}', OLLAMA_NUM_PARALLEL='1', OLLAMA_KEEP_ALIVE='5m')
        with (home / 'ollama.log').open('w') as log, child(
                [ollama, 'serve'], home, service, stdout=log, stderr=log) as server:
            install(server, port)
            with child([binary, project], project, dict(env, MOLT_REDUCED_MOTION='1'),
                       stdin=sp.PIPE, stdout=sp.PIPE) as app:
                print('Warmup (excluded):', turn(app, server, warmup=True))
                rows = []
                for _ in range(5):
                    time.sleep(1)
                    rows.append(turn(app, server))
                    print('Trial:', json.dumps(rows[-1]), flush=True)
                app.stdin.write(b'q')
                app.stdin.flush()
                if app.wait(timeout=10) or list(project.iterdir()):
                    raise RuntimeError('Unclean exit or project modified')
                if len({row['input'] for row in rows}) != 1:
                    raise RuntimeError('Input count changed between measured requests')
                print('Median:', {k: statistics.median(r[k] for r in rows)
                                  for k in ('preview_us', 'wall_us', 'cpu_ms', 'peak_mib')})


if __name__ == '__main__':
    argparse.ArgumentParser(description=__doc__).parse_args()
    if sys.platform != 'darwin':
        raise SystemExit('macOS only')
    lib = c.CDLL('/usr/lib/libproc.dylib')
    ratio = (c.c_uint32 * 2)()
    if c.CDLL(None).mach_timebase_info(ratio):
        raise RuntimeError('Mach timebase unavailable')
    tick_ns = ratio[0] / ratio[1]
    main()
