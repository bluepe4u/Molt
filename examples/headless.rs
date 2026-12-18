//! Minimal terminal host for the same jobs used by the desktop. No login, GUI or storage.
use molt::{
    agent::{Policy, Role, SHELL, Session},
    provider::{Model, Provider},
};
use std::{
    io::{self, IsTerminal, Write},
    path::Path,
    sync::atomic::AtomicBool,
    time::Instant,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [model, folder, task] = args.as_slice() else {
        return Err("Usage: headless <ollama-model> <project-directory> '<task>'".into());
    };
    let cwd = Path::new(folder).canonicalize()?;
    if !cwd.is_dir() || task.trim().is_empty() {
        return Err("Provide a folder and a nonempty task".into());
    }
    let mut session = Session::new(cwd);
    session.model = Model::new(Provider::Ollama).with_id(model);
    session.policy = Policy::Ask;
    let stop = AtomicBool::new(false);
    let mut job = session.submit(task.clone(), None);
    let mut elapsed = std::time::Duration::ZERO;
    loop {
        let started = Instant::now();
        let reply = job.run(&stop);
        elapsed += started.elapsed();
        session.meter.elapsed_s = elapsed.as_secs();
        if let Some(next) = session.receive(reply) {
            job = next;
            continue;
        }
        let Some(proposal) = session.review() else {
            let last = session.history.last().ok_or("No final answer")?;
            let mut text = String::new();
            for ch in last.text.chars() {
                if ch.is_control() && ch != '\n' {
                    text.extend(ch.escape_default());
                } else {
                    text.push(ch);
                }
            }
            if last.role != Role::Assistant {
                return Err(text.into());
            }
            println!("{text}");
            break;
        };
        let call = session.meter.calls;
        if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
            session.end("Denied".into());
            return Err("Shell review needs an interactive terminal. Nothing was run.".into());
        }
        let mut stderr = io::stderr().lock();
        writeln!(
            stderr,
            "\nShell: {SHELL}   Timeout: {}s\nDirectory: {}\n--- script ---\n{}\n--- end ---",
            proposal.timeout_s,
            session.cwd().display(),
            proposal.command
        )?;
        write!(
            stderr,
            "Type run {call} to approve once, anything else to deny: "
        )?;
        stderr.flush()?;
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        if line.trim_end_matches(['\r', '\n']) != format!("run {call}") {
            session.end("Denied".into());
            return Err("Denied. This command was not run.".into());
        }
        job = session.approve(call).ok_or("Review expired")?;
    }
    Ok(())
}
