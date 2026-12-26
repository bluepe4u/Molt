//! Research runner for disposable benchmark containers. Never shipped, and not Molt's
//! interactive behavior: nobody reviews the commands. See bench/README.md.
use molt::{
    agent::{Limits, Policy, Role, Session},
    provider::{Consent, Gateway, Protocol},
};
use serde_json::json;
use std::{
    error::Error,
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    thread,
    time::Instant,
};

const USAGE: &str = "Usage: bench --relay <host:port> --model <id> --effort <level> --workdir <directory> --task <file> --logs <directory> [--max-calls <n>]";

struct Args {
    host: String,
    port: u16,
    model: String,
    effort: String,
    workdir: PathBuf,
    task: String,
    logs: PathBuf,
    max_calls: Option<usize>,
}

fn args() -> Result<Args, Box<dyn Error>> {
    let mut values = std::collections::BTreeMap::new();
    let mut rest = std::env::args().skip(1);
    while let Some(flag) = rest.next() {
        let known = [
            "--relay",
            "--model",
            "--effort",
            "--workdir",
            "--task",
            "--logs",
            "--max-calls",
        ];
        let value = rest.next().ok_or(USAGE)?;
        if !known.contains(&flag.as_str()) || values.insert(flag, value).is_some() {
            return Err(USAGE.into());
        }
    }
    let mut take = |flag: &str| values.remove(flag).ok_or(USAGE);
    let relay = take("--relay")?;
    let (host, port) = relay.rsplit_once(':').ok_or(USAGE)?;
    Ok(Args {
        host: host.into(),
        port: port.parse()?,
        model: take("--model")?,
        effort: take("--effort")?,
        workdir: Path::new(&take("--workdir")?).canonicalize()?,
        task: fs::read_to_string(take("--task")?)?,
        logs: take("--logs")?.into(),
        max_calls: take("--max-calls").ok().map(|n| n.parse()).transpose()?,
    })
}

/// Full access without a person is only acceptable where nothing can be lost.
fn disposable() -> bool {
    ["/.dockerenv", "/run/.containerenv"]
        .iter()
        .any(|marker| Path::new(marker).exists())
}

fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::other("no address");
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, std::time::Duration::from_secs(10)) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

fn copy(mut from: TcpStream, mut to: TcpStream) {
    let _ = io::copy(&mut from, &mut to);
    let _ = to.shutdown(Shutdown::Write);
}

/// Saves the bytes before it passes them on, so a call that cannot be saved is not made.
fn copy_and_save(mut from: TcpStream, mut to: TcpStream, mut file: fs::File) -> io::Result<()> {
    let mut buffer = [0; 16 * 1024];
    loop {
        let n = from.read(&mut buffer)?;
        if n == 0 {
            return to.shutdown(Shutdown::Write);
        }
        if let Err(error) = file.write_all(&buffer[..n]) {
            let _ = to.shutdown(Shutdown::Both);
            return Err(error);
        }
        to.write_all(&buffer[..n])?;
    }
}

/// Molt only calls loopback, and the relay listens on the benchmark host. Carry bytes
/// between them on the same port number, so that the Host header stays correct.
///
/// Molt opens one connection per model call. Each call goes to its own numbered file,
/// because the history does not show what the model removed from its context.
fn tunnel(host: String, port: u16, requests: PathBuf) -> io::Result<()> {
    drop(connect(&host, port)?);
    fs::create_dir_all(&requests)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    thread::spawn(move || {
        for (index, client) in listener.incoming().flatten().enumerate() {
            let host = host.clone();
            let path = requests.join(format!("{:03}.http", index + 1));
            thread::spawn(move || -> io::Result<()> {
                let file = fs::File::create_new(path)?;
                let relay = connect(&host, port)?;
                let (reader, writer) = (client.try_clone()?, relay.try_clone()?);
                let upload = thread::spawn(move || copy_and_save(reader, writer, file));
                copy(relay, client);
                let _ = upload.join();
                Ok(())
            });
        }
    });
    Ok(())
}

fn save(path: &Path, value: &impl serde::Serialize) -> io::Result<()> {
    let partial = path.with_extension("partial");
    fs::write(&partial, serde_json::to_vec_pretty(value)?)?;
    fs::rename(partial, path)
}

/// Written after every step, so that a run cut off by the time limit still has its numbers.
fn record(args: &Args, session: &Session, commands: usize, status: &str) -> io::Result<()> {
    let note = session
        .history
        .last()
        .filter(|entry| entry.role == Role::Notice)
        .map(|entry| &entry.text);
    save(&args.logs.join("history.json"), &session.history)?;
    save(
        &args.logs.join("result.json"),
        &json!({
            "status": status, "note": note, "model": args.model, "effort": args.effort,
            "commands": commands, "elapsed_s": session.meter.elapsed_s,
            "calls": session.meter.calls, "usage": session.meter.details,
            "version": env!("CARGO_PKG_VERSION"), "revision": option_env!("MOLT_REVISION"),
        }),
    )
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = args()?;
    if !disposable() {
        return Err("This runner executes every command without review. It only starts inside a disposable container.".into());
    }
    if args.task.trim().is_empty() {
        return Err("The task is empty.".into());
    }
    let gateway = Gateway {
        protocol: Protocol::OpenAI,
        port: args.port,
    };
    let mut session = Session::new(args.workdir.clone());
    session.model = gateway.model(&args.model)?;
    session.model.effort = args.effort.clone();
    if !session.model.valid() {
        return Err("This model does not offer that effort.".into());
    }
    session.policy = Policy::FullAccess;
    // The limits the desktop gives a Full access turn, unless the run sets another cap.
    let mut limits = Limits::for_turn(&session.model, session.policy);
    limits.max_calls = args.max_calls.unwrap_or(limits.max_calls);
    fs::create_dir_all(&args.logs)?;
    tunnel(args.host.clone(), args.port, args.logs.join("requests"))
        .map_err(|e| format!("Cannot reach the relay at {}:{}: {e}", args.host, args.port))?;

    let stop = AtomicBool::new(false);
    let started = Instant::now();
    let mut commands = 0;
    let mut job = session.submit_with_limits(
        args.task.clone(),
        "",
        Some(Consent::Api(gateway)),
        false,
        limits,
    );
    loop {
        // Stream like the desktop does.
        let reply = job.run_streaming(&stop, |_| ());
        session.meter.elapsed_s = started.elapsed().as_secs();
        let Some(next) = session.receive(reply) else {
            break;
        };
        job = next;
        commands += usize::from(job.running_shell());
        record(&args, &session, commands, "running")?;
    }
    let last = session.history.last().ok_or("No reply")?;
    let status = match last.role {
        Role::Assistant => "answered",
        _ if last.text.starts_with("Step limit reached") => "step_limit",
        _ => "error",
    };
    record(&args, &session, commands, status)?;
    writeln!(io::stdout(), "{status}: {}", last.text)?;
    if status != "answered" {
        return Err("The run ended early.".into());
    }
    Ok(())
}
