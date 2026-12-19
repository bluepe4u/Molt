"""Build an instrumented window in a disposable source copy and exercise real PTYs."""
from pathlib import Path
import os, sys, shutil, subprocess as sp, tempfile, threading, http.server, time
if os.name == 'nt':
    from psutil import pid_exists
else:
    def pid_exists(pid):
        try: os.kill(pid, 0)
        except ProcessLookupError: return False
        return True

REPO = Path.cwd()
TARGET = Path(os.environ.get('CARGO_TARGET_DIR', 'target')).resolve()
HOSTED = os.getenv('GITHUB_ACTIONS') == 'true'
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/':
            received.set()
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'Local preview QA')
    def log_message(self, *args): pass

with tempfile.TemporaryDirectory() as t:
    base = Path(t).resolve()
    for name in ['src','assets','examples']:
        shutil.copytree(REPO/name,base/name)
    shutil.copy('Cargo.lock', base)
    (base/'Cargo.toml').write_text(Path('Cargo.toml').read_text().replace('[[bin]]\nname = "molt"', '[[bin]]\nname = "interaction"'))
    shutil.copy('scripts/qualification/driver.rs',base/'src/driver.rs')
    main = base/'src/main.rs'
    text = main.read_text().replace('fn main() ->','mod driver;\nfn main() ->').replace('1280., 840.', '810., 580.').replace('Box::new(Molt::new(&cc.egui_ctx, cwd))','Box::new(driver::Driver::new(Molt::new(&cc.egui_ctx, cwd)))')
    assert 'driver::Driver' in text
    main.write_text(text.replace('#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]',''))
    profile = 'release' if HOSTED else 'debug'
    sp.run(['cargo','build','--locked','--target-dir',TARGET,'--bin','interaction']+(['--release'] if HOSTED else ['--offline']),cwd=base,check=True)
    binary=TARGET/profile/('interaction.exe' if os.name=='nt' else 'interaction')
    project=base/'test project'
    home=base/'home'
    project.mkdir();home.mkdir()
    received=threading.Event()
    with http.server.HTTPServer(('127.0.0.1',0),Handler) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        env=dict(os.environ, HOME=str(home), USERPROFILE=str(home), MOLT_REDUCED_MOTION='1', QA_PORT=str(server.server_port))
        if sys.platform=='linux':
            env['BROWSER']='google-chrome --headless --disable-gpu --no-first-run --user-data-dir='+str(home/'chrome')+' %s'
        proc=sp.Popen([binary,project],cwd=project,env=env)
        try:
            code=proc.wait(timeout=90)
            assert code==0 and (project/'passed').exists(),code
            pid=int((project/'pid').read_text().strip())
            for i in range(40):
                if not pid_exists(pid): break
                time.sleep(.1)
            assert not pid_exists(pid), 'terminal leaked after quit'
            snapshots=list((home/'.molt').glob('*.json'))
            assert snapshots and all(b'probe07' not in p.read_bytes() for p in snapshots)
            print('PASS: native window, review, line I/O, resize, interrupt, stop, loopback URL, quit/reap, snapshot isolation')
            if HOSTED:
                print('Browser GET /:',received.wait(12))
        finally:
            if proc.poll() is None: proc.kill();proc.wait()
            server.shutdown()
