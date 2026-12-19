"""Diagnostic, not part of the benchmark. Sample only a disposable Molt process."""
from pathlib import Path
import os, subprocess as sp, tempfile, time
import psutil

if os.getenv('RUNNER_ENVIRONMENT')!='github-hosted':
    raise SystemExit('Hosted Mac only')
with tempfile.TemporaryDirectory() as temp:
    root=Path(temp)/'empty'
    root.mkdir()
    pidfile=Path(temp)/'trace.txt'
    c=sp.Popen([Path('target/release/molt').resolve(),root],env=dict(os.environ,HOME=temp),cwd=root)
    try:
        time.sleep(15)
        proc=psutil.Process(c.pid)
        threads={x.id:x.user_time+x.system_time for x in proc.threads()}
        time.sleep(10)
        print('CPU per thread over 10 seconds (thread ID, seconds):',[(x.id,round(x.user_time+x.system_time-threads[x.id],4)) for x in proc.threads() if x.id in threads])
        sp.run(['sample',str(c.pid),'5','5','-file',pidfile],timeout=50,check=True)
        trace=pidfile.read_text(errors='replace')
        print(trace.split('Binary Images:')[0][:35000])
        print(trace.split('Sort by top of stack')[-1][:1500])
    finally:
        c.terminate();c.wait(timeout=5)
