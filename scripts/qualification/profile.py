"""Count eframe passes on a separate diagnostic build, outside the matched trials."""
from pathlib import Path
import os, subprocess as sp, tempfile, time

if os.getenv('RUNNER_ENVIRONMENT')!='github-hosted':
    raise SystemExit('Hosted Mac only')
main=Path('src/main.rs')
s=main.read_text().replace('1280., 840.', '900., 640.')
assert s.count('        self.show(ctx);')==1
main.write_text(s.replace('        self.show(ctx);','''        self.show(ctx);
        eprintln!("QA_PASS {}", ctx.cumulative_pass_nr());'''))
sp.run(['cargo','build','--locked','--release'],check=True)
with tempfile.TemporaryDirectory() as temp:
    root=Path(temp)/'empty'
    root.mkdir()
    trace=Path(temp)/'frames.txt'
    with trace.open('w') as f:
        c=sp.Popen([Path('target/release/molt').resolve(),root],env=dict(os.environ,HOME=temp),cwd=root,stderr=f)
        try:
            time.sleep(15)
            for i in range(5):
                assert c.poll() is None
                print('DIAGNOSTIC', i*5, 's passes',trace.read_text().count('QA_PASS '),'CPU time',sp.check_output(['ps','-p',str(c.pid),'-o','time='],text=True).strip())
                if i<4: time.sleep(5)
        finally:
            c.terminate();c.wait(timeout=5)
