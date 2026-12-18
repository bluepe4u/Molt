//! Blocking process supervision. Called only on a worker thread.
use process_wrap::std::*;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Command, ExitStatus, Stdio},
    sync::atomic::{AtomicBool, Ordering},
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

fn supervised(cmd: Command) -> CommandWrap {
    let mut wrapped = CommandWrap::from(cmd);
    #[cfg(unix)]
    wrapped.wrap(ProcessGroup::leader());
    #[cfg(windows)]
    wrapped.wrap(CreationFlags(0x08000000)).wrap(JobObject); // CREATE_NO_WINDOW
    wrapped
}

/// Run a bounded request/reply protocol. Unlike capture, stdin must stay open
/// until the last response. The server is disposable, never a resident daemon.
pub(crate) fn exchange<T: Send + 'static>(
    mut cmd: Command,
    timeout: Duration,
    stop: &AtomicBool,
    protocol: impl FnOnce(std::process::ChildStdin, std::process::ChildStdout) -> Option<T>
    + Send
    + 'static,
) -> Option<T> {
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = supervised(cmd).spawn().ok()?;
    let input = child.stdin().take().unwrap();
    let output = child.stdout().take().unwrap();
    let started = Instant::now();
    let worker = thread::spawn(move || protocol(input, output));
    while !worker.is_finished() && !stop.load(Ordering::Relaxed) && started.elapsed() < timeout {
        thread::sleep(Duration::from_millis(25));
    }
    let complete = worker.is_finished() && started.elapsed() < timeout;
    let _ = child.kill();
    let _ = child.wait();
    if !complete || stop.load(Ordering::Relaxed) {
        return None;
    }
    worker.join().ok()?
}

pub fn capture(
    cmd: Command,
    input: Option<Vec<u8>>,
    limit: usize,
    timeout: Duration,
    stop: &AtomicBool,
) -> io::Result<Output> {
    capture_live(cmd, input, limit, timeout, stop, Watch::default())
}

pub(crate) fn capture_live(
    mut cmd: Command,
    input: Option<Vec<u8>>,
    limit: usize,
    timeout: Duration,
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
    let stdout = child.stdout().take().unwrap();
    let stderr = child.stderr().take().unwrap();
    let out = thread::spawn(move || drain(stdout, limit, watch.stdout));
    let err = thread::spawn(move || drain(stderr, limit, watch.stderr));
    let writer = input.map(|input| {
        let mut stdin = child.stdin().take().unwrap();
        thread::spawn(move || stdin.write_all(&input))
    });
    let status = loop {
        let stopped = stop.load(Ordering::Relaxed);
        if stopped || start.elapsed() >= timeout {
            let _ = child.kill();
            return Err(if stopped {
                io::Error::other("Stopped")
            } else {
                io::Error::new(io::ErrorKind::TimedOut, "Time limit reached")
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
        let err = capture_live(cmd, None, 1024, Duration::from_secs(3), &stop, watch)
            .err()
            .unwrap();
        assert_eq!(err.to_string(), "Stopped");
        assert!(stop.load(Ordering::Relaxed));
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
