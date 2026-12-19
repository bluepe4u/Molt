//! Minimal terminal host for the same jobs used by the desktop. No login, GUI or storage.
use molt::{
    agent::{Policy, Role, SHELL, Session},
    provider::{Consent, Gateway, Model, Protocol, Provider, verify},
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

fn protocol(name: &str) -> Result<Protocol, &'static str> {
    match name {
        "openai" => Ok(Protocol::OpenAI),
        "anthropic" => Ok(Protocol::Anthropic),
        "gemini" => Ok(Protocol::Gemini),
        _ => Err("Use anthropic, openai or gemini."),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    const USAGE: &str = "Usage: headless [--api <service> <port> | --direct <service>] <model> <directory> '<task>' or headless --verify <service> <model>";
    let (model, folder, task) = match args.as_slice() {
        [flag, service, id] if flag == "--verify" => {
            let p = protocol(service)?;
            let model = p.direct(id)?;
            let question = format!(
                "{} · {} · https://{}\nOne potentially billable request using the saved key: Reply with exactly MOLT_OK. No tools, project or history. Output limit: 512 tokens.",
                p.name(),
                model.id,
                p.host()
            );
            if !confirm(&question, "verify api")? {
                return Err("Verification canceled. Nothing sent.".into());
            }
            println!("{}", verify(&model, &AtomicBool::new(false))?);
            return Ok(());
        }
        [flag, service, id, folder, task] if flag == "--direct" => {
            (protocol(service)?.direct(id)?, folder, task)
        }
        [id, folder, task] if !id.starts_with('-') => {
            (Model::new(Provider::Ollama).with_id(id), folder, task)
        }
        [flag, service, port, id, folder, task] if flag == "--api" => {
            let protocol = protocol(service)?;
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
    } else if let Provider::Direct(p) = model.provider {
        let question = format!(
            "{} · {} via https://{}\nSend the task, context and results with the OS-stored key? API charges apply for up to 32 requests. Scripts still need review.",
            p.name(),
            model.id,
            p.host()
        );
        if !confirm(&question, "send direct")? {
            return Err("No API confirmation. Nothing sent.".into());
        }
        Some(Consent::Direct(p))
    } else {
        None
    };
    session.model = model;
    session.policy = Policy::Manual;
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
