//! Minimal terminal host for the same jobs used by the desktop. No login, GUI or storage.
use molt::{
    agent::{Policy, Role, SHELL, Session},
    provider::{Consent, Gateway, Model, Protocol, Provider},
};
use std::{
    io::{self, IsTerminal, Write},
    path::Path,
    sync::atomic::AtomicBool,
    time::Instant,
};

fn confirm(question: &str, expected: &str) -> io::Result<bool> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Ok(false);
    }
    let mut stderr = io::stderr().lock();
    write!(
        stderr,
        "{question}\nType {expected} to allow once, anything else to deny: "
    )?;
    stderr.flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']) == expected)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    const USAGE: &str = "Usage: headless [--api <anthropic|openai|gemini> <port>] <model> <project-directory> '<task>'";
    let (model, folder, task) = match args.as_slice() {
        [id, folder, task] if id != "--api" => {
            (Model::new(Provider::Ollama).with_id(id), folder, task)
        }
        [flag, service, port, id, folder, task] if flag == "--api" => {
            let protocol = match service.as_str() {
                "anthropic" => Protocol::Anthropic,
                "openai" => Protocol::OpenAI,
                "gemini" => Protocol::Gemini,
                _ => return Err("Use anthropic, openai or gemini.".into()),
            };
            let gateway = Gateway {
                protocol,
                port: port.parse()?,
            };
            (gateway.model(id)?, folder, task)
        }
        _ => return Err(USAGE.into()),
    };
    let cwd = Path::new(folder).canonicalize()?;
    if !cwd.is_dir() || task.trim().is_empty() {
        return Err("Provide a folder and a nonempty task".into());
    }
    let mut session = Session::new(cwd);
    let consent = if let Provider::Api(gateway) = model.provider {
        let question = format!(
            "{} · {} via http://127.0.0.1:{}\nSend the task, working context and follow-up results to this trusted gateway? API charges may apply for this turn (up to 32 requests). This does not approve any scripts.",
            gateway.protocol.name(),
            model.id,
            gateway.port
        );
        if !confirm(&question, "send api")? {
            return Err("API turn needs interactive confirmation. Nothing was sent.".into());
        }
        Some(Consent::Api(gateway))
    } else {
        None
    };
    session.model = model;
    session.policy = Policy::Ask;
    let stop = AtomicBool::new(false);
    let mut job = session.submit(task.clone(), consent);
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
        let question = format!(
            "\nShell: {SHELL}   Timeout: {}s\nDirectory: {}\n--- script ---\n{}\n--- end ---",
            proposal.timeout_s,
            session.cwd().display(),
            proposal.command
        );
        if !confirm(&question, &format!("run {call}"))? {
            session.end("Denied".into());
            return Err("Denied. This command was not run.".into());
        }
        job = session.approve(call).ok_or("Review expired")?;
    }
    Ok(())
}
