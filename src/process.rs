//! Blocking process supervision. Called only on a worker thread.
use process_wrap::std::*;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub struct Output {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

pub(crate) type Observer = Box<dyn FnMut(&str) + Send>;

#[derive(Default)]
pub(crate) struct Watch {
    pub stdout: Option<Observer>,
    pub stderr: Option<Observer>,
}

// Accumulate complete UTF-8 lines directly in the bounded final capture. Drain
// overflow without forwarding it or letting the child block on a full pipe.
fn drain(reader: impl Read, limit: usize, mut observe: Option<Observer>) -> io::Result<String> {
    let mut reader = BufReader::new(reader);
    let mut bytes = Vec::new();
    let mut bounded = reader.by_ref().take(limit as u64);
    if let Some(callback) = observe.as_mut() {
        loop {
            let start = bytes.len();
            if bounded.read_until(b'\n', &mut bytes)? == 0 {
                break;
            }
            if let Ok(line) = std::str::from_utf8(&bytes[start..]) {
                callback(line);
            }
        }
    } else {
        bounded.read_to_end(&mut bytes)?;
    }
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if io::copy(&mut reader, &mut io::sink())? > 0 {
        text.push_str("\n[output truncated]");
    }
    Ok(text)
}

// Count response bytes before line buffering, including split UTF-8 and
// non-streaming replies. Diagnostic stderr cannot keep an inference alive.
struct ResponseReader<R> {
    reader: R,
    progress: Option<Arc<Mutex<Instant>>>,
}
impl<R: Read> Read for ResponseReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.reader.read(buf)?;
        if n > 0
            && let Some(last) = &self.progress
        {
            *last.lock().unwrap() = Instant::now();
        }
        Ok(n)
    }
}

fn supervised(cmd: Command) -> CommandWrap {
    let mut wrapped = CommandWrap::from(cmd);
    #[cfg(unix)]
    wrapped.wrap(ProcessGroup::leader());
    #[cfg(windows)]
    wrapped.wrap(CreationFlags(0x08000000)).wrap(JobObject); // CREATE_NO_WINDOW
    wrapped
}

pub fn capture(
    cmd: Command,
    input: Option<Vec<u8>>,
    limit: usize,
    timeout: Duration,
    stop: &AtomicBool,
) -> io::Result<Output> {
    capture_live(cmd, input, limit, timeout, None, stop, Watch::default())
}

pub(crate) fn capture_live(
    mut cmd: Command,
    input: Option<Vec<u8>>,
    limit: usize,
    timeout: Duration,
    idle: Option<Duration>,
    stop: &AtomicBool,
    watch: Watch,
) -> io::Result<Output> {
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut wrapped = supervised(cmd);
    if stop.load(Ordering::Relaxed) {
        return Err(io::Error::other("Stopped"));
    }
    let mut child = wrapped.spawn()?;
    let start = Instant::now();
    let progress = idle.map(|_| Arc::new(Mutex::new(start)));
    let stdout = ResponseReader {
        reader: child.stdout().take().unwrap(),
        progress: progress.clone(),
    };
    let stderr = child.stderr().take().unwrap();
    let out = thread::spawn(move || drain(stdout, limit, watch.stdout));
    let err = thread::spawn(move || drain(stderr, limit, watch.stderr));
    let writer = input.map(|input| {
        let mut stdin = child.stdin().take().unwrap();
        thread::spawn(move || stdin.write_all(&input))
    });
    let status = loop {
        let stopped = stop.load(Ordering::Relaxed);
        let stalled = idle
            .zip(progress.as_ref())
            .is_some_and(|(limit, last)| last.lock().unwrap().elapsed() >= limit);
        if stopped || start.elapsed() >= timeout || stalled {
            let _ = child.kill();
            return Err(if stopped {
                io::Error::other("Stopped")
            } else {
                let reason = if stalled {
                    "Idle time limit reached"
                } else {
                    "Time limit reached"
                };
                io::Error::new(io::ErrorKind::TimedOut, reason)
            });
        }
        match child.try_wait() {
            Ok(Some(status))
                if out.is_finished()
                    && err.is_finished()
                    && writer.as_ref().is_none_or(thread::JoinHandle::is_finished) =>
            {
                break status;
            }
            Ok(_) => thread::sleep(Duration::from_millis(30)),
            Err(error) => {
                let _ = child.kill();
                return Err(error);
            }
        }
    };
    if let Some(writer) = writer
        && status.success()
    {
        writer
            .join()
            .map_err(|_| io::Error::other("Input failed"))??;
    }
    Ok(Output {
        status,
        stdout: out
            .join()
            .map_err(|_| io::Error::other("Output failed"))??,
        stderr: err
            .join()
            .map_err(|_| io::Error::other("Error output failed"))??,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observer_handles_split_utf8_and_bounds_the_last_line() {
        let (tx, rx) = std::sync::mpsc::channel();
        let input = "🦀\ntext".as_bytes();
        let reader = input[..2].chain(&input[2..]);
        let out = drain(
            reader,
            7,
            Some(Box::new(move |s| tx.send(s.to_string()).unwrap())),
        )
        .unwrap();
        assert_eq!(out, "🦀\nte\n[output truncated]");
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["🦀\n", "te"]);
    }
    #[cfg(unix)]
    #[test]
    fn live_line_arrives_before_exit_and_stop_ends_a_stalled_stream() {
        use std::sync::Arc;
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let watch = Watch {
            stdout: Some(Box::new(move |line| {
                assert_eq!(line, "preview\n");
                signal.store(true, Ordering::Relaxed);
            })),
            stderr: None,
        };
        let mut cmd = Command::new("/bin/bash");
        cmd.env_remove("BASH_ENV")
            .args(["--noprofile", "--norc", "-c", "echo preview; sleep 10"]);
        let err = capture_live(cmd, None, 1024, Duration::from_secs(3), None, &stop, watch)
            .err()
            .unwrap();
        assert_eq!(err.to_string(), "Stopped");
        assert!(stop.load(Ordering::Relaxed));
    }
    #[cfg(unix)]
    #[test]
    fn process_idle_timer_counts_partial_lines_but_not_diagnostics() {
        let run = |script: &str, total| {
            let mut cmd = Command::new("/bin/bash");
            cmd.env_remove("BASH_ENV")
                .args(["--noprofile", "--norc", "-c", script]);
            capture_live(
                cmd,
                None,
                1024,
                Duration::from_millis(total),
                Some(Duration::from_millis(500)),
                &AtomicBool::new(false),
                Watch::default(),
            )
        };
        let steady = "for i in {1..8}; do printf x; sleep 0.1; done";
        assert_eq!(run(steady, 3000).unwrap().stdout, "xxxxxxxx");
        assert_eq!(
            run(steady, 600).err().unwrap().to_string(),
            "Time limit reached"
        );
        let err = run(
            "printf x; while :; do echo waiting >&2; sleep 0.1; done",
            3000,
        )
        .err()
        .unwrap();
        assert!(err.to_string().contains("Idle"));
    }
    #[test]
    fn truncation_is_visible() {
        assert_eq!(
            drain(&b"12345"[..], 4, None).unwrap(),
            "1234\n[output truncated]"
        );
        assert_eq!(drain(&b"1234"[..], 4, None).unwrap(), "1234");
    }
    #[test]
    fn deadline_and_stop_end_a_running_command() {
        for cancel in [true, false] {
            let stop = std::sync::Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            if cancel {
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(50));
                    flag.store(true, Ordering::Relaxed);
                });
            }
            #[cfg(unix)]
            let cmd = {
                let mut cmd = Command::new("/bin/bash");
                cmd.env_remove("BASH_ENV").args(["-c", "sleep 10 & wait"]);
                cmd
            };
            #[cfg(windows)]
            let cmd = {
                let mut cmd = Command::new("powershell.exe");
                cmd.args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Start-Sleep 10",
                ]);
                cmd
            };
            let before = Instant::now();
            let err = capture(cmd, None, 100, Duration::from_millis(250), &stop)
                .err()
                .unwrap();
            assert_eq!(err.kind() == io::ErrorKind::TimedOut, !cancel);
            assert!(before.elapsed() < Duration::from_secs(3));
        }
    }
}
