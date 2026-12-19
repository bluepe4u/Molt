//! Only a literal, reviewed terminal script enters this worker. It never gets
//! a chat, a provider, an approval token or the harness transcript.
use super::screen::Display;
use eframe::egui::Context;
use portable_pty::{CommandBuilder, PtySize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

enum Control {
    Resize(PtySize),
    Stop,
    Exited(std::io::Result<portable_pty::ExitStatus>),
}

pub(super) struct Process {
    control: mpsc::SyncSender<Control>,
    input: mpsc::SyncSender<Vec<u8>>,
    done: mpsc::Receiver<String>,
    handle: thread::JoinHandle<()>,
}
impl Process {
    pub fn start(
        ctx: &Context,
        root: PathBuf,
        script: String,
        size: PtySize,
        display: Arc<Mutex<Display>>,
    ) -> Self {
        let (control, commands) = mpsc::sync_channel(8);
        let (input, lines) = mpsc::sync_channel(4);
        let (result, done) = mpsc::channel();
        let worker = Worker {
            ctx: ctx.clone(),
            control: control.clone(),
            commands,
            lines,
            display,
        };
        let handle = thread::spawn(move || {
            let ctx = worker.ctx.clone();
            let status = worker
                .run(&root, &script, size)
                .unwrap_or_else(|e| format!("Terminal error: {e}"));
            let _ = result.send(status);
            ctx.request_repaint();
        });
        Self {
            control,
            input,
            done,
            handle,
        }
    }
    pub fn poll(&self) -> Option<String> {
        match self.done.try_recv() {
            Ok(status) => Some(status),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(_) => Some("Terminal worker stopped unexpectedly".into()),
        }
    }
    pub fn resize(&self, size: PtySize) -> bool {
        self.control.try_send(Control::Resize(size)).is_ok()
    }
    pub fn send(&self, input: Vec<u8>) -> bool {
        self.input.try_send(input).is_ok()
    }
    pub fn stop(&self) -> bool {
        self.control.try_send(Control::Stop).is_ok()
    }
    // Only used during application teardown, never in a rendering pass.
    pub fn shutdown(self) {
        let _ = self.control.send(Control::Stop);
        let _ = self.handle.join();
    }
}

struct Worker {
    ctx: Context,
    control: mpsc::SyncSender<Control>,
    commands: mpsc::Receiver<Control>,
    lines: mpsc::Receiver<Vec<u8>>,
    display: Arc<Mutex<Display>>,
}

type Error = Box<dyn std::error::Error + Send + Sync>;
impl Worker {
    fn run(self, root: &Path, script: &str, size: PtySize) -> Result<String, Error> {
        if root.canonicalize()? != root || !root.is_dir() || !molt::agent::reviewable_script(script)
        {
            return Err("Invalid command or project moved. Reopen the folder.".into());
        }
        let mut cmd = shell(root, script)?;
        cmd.env_remove("MOLT_TRANSCRIPT");
        cmd.env_remove("BASH_ENV");
        cmd.env("TERM", "xterm-256color");
        let pair = portable_pty::native_pty_system().openpty(size)?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        // portable-pty 0.9 sets PSEUDOCONSOLE_INHERIT_CURSOR. Windows
        // waits for the initial cursor position before attaching the child.
        // Every panel starts at 1,1. Queue this *once*, before spawning;
        // never send replies in response to process-controlled output.
        #[cfg(windows)]
        writer.write_all(b"\x1b[1;1R")?;
        let mut child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        let group = match Group::attach(&*child) {
            Ok(group) => group,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        let (drained, eof) = mpsc::channel();
        let display = self.display.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let mut chunk = [0; 8192];
            loop {
                let n = match reader.read(&mut chunk) {
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                let Ok(mut screen) = display.lock() else {
                    break;
                };
                screen.feed(&chunk[..n]);
                drop(screen);
                ctx.request_repaint_after(Duration::from_millis(32));
            }
            let _ = drained.send(());
        });
        // A child not reading stdin must not prevent Stop or resize.
        thread::spawn(move || {
            for line in self.lines {
                if writer
                    .write_all(&line)
                    .and_then(|_| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        thread::spawn(move || {
            let _ = self.control.send(Control::Exited(child.wait()));
        });
        let mut stopped = false;
        let mut group = Some(group);
        let status = loop {
            match self.commands.recv()? {
                Control::Resize(size) if !stopped => {
                    if pair.master.resize(size).is_ok()
                        && let Ok(mut screen) = self.display.lock()
                    {
                        screen.resize(size);
                        self.ctx.request_repaint();
                    }
                }
                Control::Resize(_) => (),
                Control::Stop => {
                    stopped = true;
                    drop(group.take());
                }
                Control::Exited(status) => break status,
            }
        };
        drop(group);
        drop(pair.master);
        // Drain final bytes before delivering completion. A detached program
        // inheriting a tty descriptor must not hold application shutdown open.
        let _ = eof.recv_timeout(Duration::from_secs(1));
        Ok(if stopped {
            "Stopped".into()
        } else {
            format!("Exit {}", status?.exit_code())
        })
    }
}

#[cfg(unix)]
fn shell(root: &Path, script: &str) -> Result<CommandBuilder, Error> {
    let mut cmd = CommandBuilder::new("/bin/bash");
    cmd.cwd(root);
    // portable-pty may fall back to HOME if the directory disappears. Check
    // the actual launch directory before exec; never interpolate the script.
    cmd.args(["--noprofile", "--norc", "-c", r#"[[ $(builtin pwd -P) == "$1" ]] || exit 125; exec /bin/bash --noprofile --norc -c -- "$2""#, "molt"]);
    cmd.arg(root);
    cmd.arg(script);
    Ok(cmd)
}

#[cfg(windows)]
fn shell(root: &Path, script: &str) -> Result<CommandBuilder, Error> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let system = std::env::var_os("SystemRoot").ok_or("No Windows system directory")?;
    let mut cmd = CommandBuilder::new(
        PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    let path = root.to_str().ok_or("Invalid working directory")?;
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    if path.as_bytes().get(1) != Some(&b':') {
        return Err("Use a local drive for the terminal".into());
    }
    // Windows PowerShell expects a drive path, not a verbatim Win32 prefix.
    cmd.cwd(path);
    cmd.env("MOLT_PTY_ROOT", path);
    // EncodedCommand avoids Win32 argument requoting and preserves Unicode.
    let body =
        format!("if ((Get-Location).ProviderPath -ne $env:MOLT_PTY_ROOT) {{exit 125}}\r\n{script}");
    let bytes = body
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    cmd.args([
        "-NoLogo",
        "-NoProfile",
        "-EncodedCommand",
        &STANDARD.encode(bytes),
    ]);
    Ok(cmd)
}

#[cfg(unix)]
struct Group(libc::pid_t);
#[cfg(unix)]
impl Group {
    fn attach(child: &dyn portable_pty::Child) -> Result<Self, Error> {
        let pid = child.process_id().ok_or("Missing PTY child")?;
        Ok(Self(i32::try_from(pid)?))
    }
}
#[cfg(unix)]
impl Drop for Group {
    fn drop(&mut self) {
        // SAFETY: portable-pty calls setsid before exec. Only address that
        // child's process group, never the desktop group or all processes.
        if self.0 > 1 {
            unsafe {
                libc::killpg(self.0, libc::SIGKILL);
            }
        }
    }
}

#[cfg(windows)]
struct Group {
    _job: std::os::windows::io::OwnedHandle,
}
#[cfg(windows)]
impl Group {
    fn attach(child: &dyn portable_pty::Child) -> Result<Self, Error> {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::JobObjects::*;
        let proc = child.as_raw_handle().ok_or("Missing ConPTY child")?;
        // SAFETY: own the new handle exactly once, borrow the live process
        // handle during assignment, and use the matching native limits size.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let owned = OwnedHandle::from_raw_handle(job);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            ) == 0
                || AssignProcessToJobObject(job, proc) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
            Ok(Self { _job: owned })
        }
    }
}
