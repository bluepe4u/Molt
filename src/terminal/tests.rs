use super::*;
use std::{
    fs, thread,
    time::{Duration, Instant},
};

#[track_caller]
fn wait(mut ready: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    while !ready() {
        assert!(Instant::now() < limit, "terminal did not settle");
        thread::sleep(Duration::from_millis(15));
    }
}
fn text(t: &Tab) -> String {
    let mut lines = vec![];
    let mut d = t.display.as_ref().unwrap().lock().unwrap();
    d.refresh(&mut lines);
    lines.join("\n")
}
#[test]
fn bounded_screen_handles_progress_split_utf8_and_untrusted_controls() {
    let mut d = Display::new(PtySize::default());
    let mut lines = vec![];
    for i in 0..2000 {
        d.feed(format!("line-{i}\r\n").as_bytes());
    }
    d.feed(b"10%\r\x1b[32m100%\x1b[0m\x1b]52;c;ignored\x07 \xc3");
    d.feed(b"\xa9");
    d.refresh(&mut lines);
    assert!(lines.len() <= 1024 && lines.len() >= 1000);
    assert!(!lines.iter().any(|s| s == "line-0"));
    assert!(lines.contains(&"line-1999".to_owned()));
    assert_eq!(lines.last().unwrap(), "100% é");
}

#[test]
fn real_terminal_tty_input_resize_and_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("project with spaces");
    fs::create_dir(&root).unwrap();
    let ctx = Context::default();
    let mut terms = Terminals::default();
    #[cfg(unix)]
    let script = r#"test -t 0 && test -t 1 && test -z "$MOLT_TRANSCRIPT" || exit 3; echo ready > ready; read -r a; stty size; echo "line:$a""#;
    #[cfg(windows)]
    let script = r#"if ($env:MOLT_TRANSCRIPT) { exit 3 }; Set-Content ready ok; $a = Read-Host; Write-Output "line:$a""#;
    terms.start(&ctx, root.clone(), script.into());
    wait(|| {
        terms.poll();
        assert!(terms.active(&root), "{}", terms.0[&root].status);
        root.join("ready").exists()
    });
    assert!(terms.active(root.parent().unwrap()));
    assert!(terms.active(&root.join("sub")));
    assert!(!terms.active(&root.with_file_name("sibling")));
    let tab = &terms.0[&root];
    let proc = tab.process.as_ref().unwrap();
    assert!(proc.resize(PtySize {
        cols: 76,
        rows: 19,
        ..Default::default()
    }));
    wait(|| tab.display.as_ref().unwrap().lock().unwrap().dimensions() == (19, 76));
    assert!(proc.send(b"answer\r".to_vec()));
    wait(|| {
        terms.poll();
        !terms.active(&root)
    });
    let output = text(&terms.0[&root]);
    assert_eq!(terms.0[&root].status, "Exit 0", "{output}");
    assert!(output.contains("line:answer"), "{output}");
    #[cfg(unix)]
    assert!(output.contains("19 76"), "{output}");
}
#[test]
fn missing_directory_never_runs_in_a_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("missing");
    let mut terms = Terminals::default();
    terms.start(
        &Context::default(),
        root.clone(),
        "echo wrong-folder".into(),
    );
    wait(|| {
        terms.poll();
        !terms.active(&root)
    });
    assert!(terms.0[&root].status.starts_with("Terminal error"));
    assert!(!text(&terms.0[&root]).contains("wrong-folder"));
}

#[cfg(unix)]
fn child_exited(pid: i32) -> bool {
    // SAFETY: signal 0 only tests whether the fixture child exists.
    if unsafe { libc::kill(pid, 0) } != 0 {
        return std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
    }
    // A container's PID 1 may leave the orphaned sleep as a zombie.
    // Its PID still exists, but only state Z confirms it has exited.
    cfg!(target_os = "linux")
        && fs::read_to_string(format!("/proc/{pid}/status"))
            .is_ok_and(|status| status.lines().any(|line| line.starts_with("State:\tZ ")))
}

#[test]
fn stop_and_shutdown_reap_running_terminals() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut terms = Terminals::default();
    #[cfg(unix)]
    // Ignore SIGHUP so killing only the shell leaves sleep alive for the check below.
    let script = "trap '' HUP; sleep 60 & echo $! > pid; wait";
    #[cfg(windows)]
    let script = "Set-Content pid $PID; Start-Sleep -Seconds 60";
    for shutdown in [false, true] {
        terms.start(&Context::default(), root.clone(), script.into());
        let file = root.join("pid");
        wait(|| {
            terms.poll();
            assert!(terms.active(&root), "{}", terms.0[&root].status);
            fs::read_to_string(&file).is_ok_and(|s| !s.trim().is_empty())
        });
        if shutdown {
            terms.shutdown();
        } else {
            assert!(terms.0[&root].process.as_ref().unwrap().stop());
            wait(|| {
                terms.poll();
                !terms.active(&root)
            });
            assert_eq!(terms.0[&root].status, "Stopped");
        }
        assert!(!terms.active(&root));
        #[cfg(unix)]
        {
            let pid = fs::read_to_string(&file)
                .unwrap()
                .trim()
                .parse::<i32>()
                .unwrap();
            wait(|| child_exited(pid));
        }
        fs::remove_file(file).unwrap();
    }
}
#[cfg(unix)]
#[test]
fn interrupt_reaches_the_foreground_job() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut terms = Terminals::default();
    terms.start(
        &Context::default(),
        root.clone(),
        "trap 'exit 42' INT; echo ready > ready; read -r reply".into(),
    );
    wait(|| root.join("ready").exists());
    assert!(terms.0[&root].process.as_ref().unwrap().send(vec![3]));
    wait(|| {
        terms.poll();
        !terms.active(&root)
    });
    assert_eq!(terms.0[&root].status, "Exit 42");
}
