"""Offline, in-process egui replay. Not an OS desktop or provider benchmark."""
import io
import json
import re
import shutil
import statistics
import subprocess
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BASE = '45a0b78'
# Insert the same test into temporary copies. Only 0.5 receives previews.
TEST = r'''
    #[test]
    fn timed_replay() {
        use std::time::{Instant,Duration};
        let (ctx,mut app)=fixture();
        let session=&mut app.chats[0].session;
        for i in 0..200 {
            let role=if i%2==0 {"user"} else {"assistant"};
            session.history.push(serde_json::from_value(json!({"role":role,"text":format!("Entry {i}: {}","Repeated fixture text. ".repeat(8))})).unwrap());
        }
        let (tx,inbox)=std::sync::mpsc::channel();
        app.workers.insert(app.active,crate::Worker {
            inbox,handle:std::thread::spawn(||{}),shell:false,start:Instant::now(),
            stop:Default::default(), EXTRA_FIELDS
        });
        for _ in 0..5 {frame(&mut app,&ctx,vec![]);}
        let start=Instant::now();
        let mut first=None;
        for i in 0..=48 {
            std::thread::sleep(Duration::from_micros(1_000_000*i/60).saturating_sub(start.elapsed()));
            if i==36 {
                let msg=json!({"type":"result","subtype":"success","stop_reason":"end_turn","is_error":false,"result":"REPLAY_DELTA ".repeat(12)});
                tx.send(Completion::parse(&msg.to_string()).map(Reply::Model)).unwrap();
            } else if i<36 && i%3==0 { DELTA }
            if i<2 {continue;}
            let out=frame(&mut app,&ctx,vec![]);
            if first.is_none() && out.shapes.iter().any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().contains("REPLAY_DELTA") && s.clip_rect.intersects(t.galley.rect.translate(t.pos.to_vec2())))) {
                first=Some(start.elapsed());
            }
        }
        assert!(app.chats[0].session.history.last().unwrap().text.contains("REPLAY_DELTA"));
        println!("first_us={}",first.expect("no visible reply in 800ms").as_micros());
    }
'''


def build(tmp, old):
    dest = tmp / ('baseline' if old else 'current')
    dest.mkdir()
    if old:
        raw = subprocess.check_output(['git', 'archive', BASE], cwd=ROOT)
        with tarfile.open(fileobj=io.BytesIO(raw)) as archive:
            archive.extractall(dest, filter='data')
    else:
        for name in ('assets', 'src', 'tests', 'examples'):
            shutil.copytree(ROOT / name, dest / name)
        for name in ('Cargo.toml', 'Cargo.lock'):
            shutil.copy(ROOT / name, dest / name)
    ui = dest / 'src/ui.rs'
    test = TEST.replace('EXTRA_FIELDS', '' if old else 'mailbox:Default::default(),preview:Default::default(),')
    test = test.replace(' DELTA ', '' if old else 'app.workers[&app.active].mailbox.publish(&ctx,crate::agent::Delta::Text("REPLAY_DELTA "));')
    marker = 'mod tests {'
    ui.write_text(ui.read_text().replace(marker, marker + test, 1))
    output = subprocess.check_output(['cargo', 'test', '--offline', '--locked', '--release', '--bin', 'molt', '--no-run', '--message-format=json', '--target-dir', str(ROOT / 'target')], cwd=dest, text=True)
    return next(json.loads(line)['executable'] for line in output.splitlines() if json.loads(line).get('executable'))


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        bins = [build(tmp, old) for old in (True, False)]
        samples = [[], []]
        for trial in range(5):
            for i in [trial % 2, 1 - trial % 2]:
                result = subprocess.run(['/usr/bin/time', '-l', bins[i], 'ui::tests::timed_replay', '--exact', '--nocapture'], cwd=tmp, capture_output=True, text=True)
                if result.returncode:
                    raise RuntimeError(result.stdout + result.stderr)
                micros = int(re.search(r'first_us=(\d+)', result.stdout)[1])
                rss = int(re.search(r'(\d+)\s+maximum resident set size', result.stderr)[1])
                samples[i].append((micros, rss))
        for version, runs in zip((BASE, 'working tree'), samples):
            print(version, 'first_us, peak_bytes:', runs, 'medians:', list(map(statistics.median, zip(*runs))))
