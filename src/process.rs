//! Blocking process supervision. Called only on a worker thread.
pub mod confine;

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

#[derive(Clone, Copy)]
pub(crate) enum CaptureLimit {
    // Protocols and Git require a contiguous prefix. Never splice frames.
    Prefix(usize),
    // The end of a build log often contains the only actionable diagnostic.
    Shell,
}

fn drain(
    reader: impl Read,
    mode: CaptureLimit,
    mut observe: Option<Observer>,
) -> io::Result<String> {
    let limit = match mode {
        CaptureLimit::Prefix(n) => n,
        CaptureLimit::Shell => return drain_shell(reader, observe),
    };
    // Protocol observers parse one line at a time, only within the saved prefix.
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

// Keep raw bytes for the result. Once full, overwrite only the second half
// as a ring. The preview sees each read before those bytes can be overwritten.
fn drain_shell(mut reader: impl Read, mut observe: Option<Observer>) -> io::Result<String> {
    const HALF: usize = 16 * 1024;
    let mut bytes = vec![0; 2 * HALF];
    let mut start = 0;
    let mut total = 0u64;
    let mut pending = Vec::new();
    loop {
        let n = match reader.read(&mut bytes[start..]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if let Some(callback) = observe.as_mut() {
            pending.extend_from_slice(&bytes[start..start + n]);
            let end = complete_utf8(&pending);
            if end != 0 {
                callback(&String::from_utf8_lossy(&pending[..end]));
                pending.drain(..end);
            }
        }
        total += n as u64;
        start += n;
        if start == bytes.len() {
            start = HALF;
        }
    }
    if !pending.is_empty()
        && let Some(mut callback) = observe
    {
        callback(&String::from_utf8_lossy(&pending));
    }
    if total <= bytes.len() as u64 {
        return Ok(String::from_utf8_lossy(&bytes[..total as usize]).into_owned());
    }
    let omitted = total - bytes.len() as u64;
    let (head, tail) = bytes.split_at_mut(HALF);
    tail.rotate_left(start - HALF);
    Ok(format!(
        "{}\n[output truncated: {omitted} bytes omitted]\n{}",
        String::from_utf8_lossy(head),
        String::from_utf8_lossy(tail)
    ))
}

// Only a trailing, incomplete code point (up to three bytes) needs the next
// read. Invalid bytes elsewhere can already be displayed lossily.
fn complete_utf8(bytes: &[u8]) -> usize {
    let mut offset = bytes.len().saturating_sub(3);
    while let Err(err) = std::str::from_utf8(&bytes[offset..]) {
        offset += err.valid_up_to();
        let Some(len) = err.error_len() else {
            return offset;
        };
        offset += len;
    }
    bytes.len()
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
    capture_live(
        cmd,
        input,
        CaptureLimit::Prefix(limit),
        timeout,
        None,
        stop,
        Watch::default(),
    )
}

pub(crate) fn capture_live(
    mut cmd: Command,
    input: Option<Vec<u8>>,
    limit: CaptureLimit,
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
    fn prefix_observer_gets_whole_json_lines_and_no_overflow() {
        let first = "{\"text\":\"東京\"}\r\n";
        let second = "{\"done\":true}\n";
        let prefix = format!("{first}{second}");
        let input = format!("{prefix}ignored\n");
        let bytes = input.as_bytes();
        let (tx, rx) = std::sync::mpsc::channel();
        let text = drain(
            bytes[..11].chain(&bytes[11..]),
            CaptureLimit::Prefix(prefix.len()),
            Some(Box::new(move |line| tx.send(line.to_owned()).unwrap())),
        )
        .unwrap();
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [first, second]);
        assert_eq!(text, format!("{prefix}\n[output truncated]"));
    }

    #[test]
    fn shell_observation_preserves_the_raw_head_gap_and_tail() {
        // Both cuts split a character. Decode the two retained halves independently.
        let log = format!(
            "10%\r20%\r\n{}🦀 omitted 東京{}\r100%",
            "a".repeat(16383 - 9),
            "z".repeat(16383 - 5)
        );
        let bytes = log.as_bytes();
        let expected = format!(
            "{}\n[output truncated: {} bytes omitted]\n{}",
            String::from_utf8_lossy(&bytes[..16384]),
            bytes.len() - 32768,
            String::from_utf8_lossy(&bytes[bytes.len() - 16384..]),
        );
        for observer in [None, Some(Box::new(|_: &str| {}) as Observer)] {
            assert_eq!(
                drain(bytes, CaptureLimit::Shell, observer).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn shell_observer_keeps_streaming_across_capture_and_character_boundaries() {
        let log = format!("{}🦀\r\n{}東京", "x".repeat(32767), "line\n".repeat(10000));
        let bytes = log.as_bytes();
        for split in [32768, 32769, 32770, 32772, bytes.len() - 1] {
            let (tx, rx) = std::sync::mpsc::channel();
            let saved = drain(
                bytes[..split].chain(&bytes[split..]),
                CaptureLimit::Shell,
                Some(Box::new(move |s| tx.send(s.to_owned()).unwrap())),
            )
            .unwrap();
            let live = rx.try_iter().collect::<String>();
            assert_eq!(live.len(), log.len());
            assert_eq!(live, log);
            assert_eq!(saved, drain(bytes, CaptureLimit::Shell, None).unwrap());
        }
    }

    #[test]
    fn shell_preview_replaces_invalid_bytes_and_flushes_incomplete_utf8_at_eof() {
        let bytes = b"\xffab\xf0\x9f\xa6\x80\xe6\x9d";
        for split in 1..bytes.len() {
            let (tx, rx) = std::sync::mpsc::channel();
            let saved = drain(
                bytes[..split].chain(&bytes[split..]),
                CaptureLimit::Shell,
                Some(Box::new(move |s| tx.send(s.to_owned()).unwrap())),
            )
            .unwrap();
            assert_eq!(saved, "�ab🦀�");
            assert_eq!(rx.try_iter().collect::<String>(), saved);
        }
    }

    #[test]
    fn shell_partial_line_arrives_before_exit_and_stop_interrupts_the_stream() {
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let watch = Watch {
            stdout: Some(Box::new(move |s| {
                if !s.is_empty() {
                    signal.store(true, Ordering::Relaxed);
                }
            })),
            stderr: None,
        };
        #[cfg(unix)]
        let cmd = {
            let mut cmd = Command::new("/bin/bash");
            cmd.env_remove("BASH_ENV").args([
                "--noprofile",
                "--norc",
                "-c",
                "printf waiting; sleep 30",
            ]);
            cmd
        };
        #[cfg(windows)]
        let cmd = {
            let mut cmd = Command::new("powershell.exe");
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Console]::Out.Write('waiting'); [Console]::Out.Flush(); Start-Sleep 30",
            ]);
            cmd
        };
        let err = capture_live(
            cmd,
            None,
            CaptureLimit::Shell,
            Duration::from_secs(5),
            None,
            &stop,
            watch,
        )
        .err()
        .unwrap();
        assert_eq!(err.to_string(), "Stopped");
    }

    #[test]
    fn observer_handles_split_utf8_and_bounds_the_last_line() {
        let (tx, rx) = std::sync::mpsc::channel();
        let input = "🦀\ntext".as_bytes();
        let reader = input[..2].chain(&input[2..]);
        let out = drain(
            reader,
            CaptureLimit::Prefix(7),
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
        let err = capture_live(
            cmd,
            None,
            CaptureLimit::Prefix(1024),
            Duration::from_secs(3),
            None,
            &stop,
            watch,
        )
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
                CaptureLimit::Prefix(1024),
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
    fn only_shell_logs_keep_the_tail_and_report_the_gap() {
        let full = "x".repeat(32768);
        assert_eq!(
            drain(full.as_bytes(), CaptureLimit::Shell, None).unwrap(),
            full
        );
        for n in [1, 8191, 16384, 16385, 1_000_000] {
            let log = format!("START{}FINAL ERROR", "y".repeat(32768 - 16 + n));
            let text = drain(log.as_bytes(), CaptureLimit::Shell, None).unwrap();
            assert_eq!(
                text,
                format!(
                    "{}\n[output truncated: {n} bytes omitted]\n{}",
                    &log[..16384],
                    &log[log.len() - 16384..]
                )
            );
            let protocol = drain(log.as_bytes(), CaptureLimit::Prefix(32768), None).unwrap();
            assert_eq!(protocol, format!("{}\n[output truncated]", &log[..32768]));
        }
    }
    #[test]
    fn truncation_is_visible() {
        assert_eq!(
            drain(&b"12345"[..], CaptureLimit::Prefix(4), None).unwrap(),
            "1234\n[output truncated]"
        );
        assert_eq!(
            drain(&b"1234"[..], CaptureLimit::Prefix(4), None).unwrap(),
            "1234"
        );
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
