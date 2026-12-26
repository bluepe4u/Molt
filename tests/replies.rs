//! Offline replies through the public gateway and the real approval boundary.
use molt::{
    agent::{Job, Policy, Reply, Role, Session},
    provider::{Consent, Gateway, Protocol},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener},
    sync::atomic::AtomicBool,
    thread,
};

const COMMAND: &str = "echo 🦀";

fn whole(p: Protocol) -> Value {
    let args = json!({"command": COMMAND, "timeout_s": 17});
    match p {
        Protocol::Anthropic => json!({
            "type":"message", "role":"assistant", "stop_reason":"tool_use",
            "content":[{"type":"tool_use","name":"shell","id":"a","input":args}],
            "usage":{"input_tokens":10,"output_tokens":2}
        }),
        Protocol::OpenAI => json!({
            "status":"completed",
            "output":[{"type":"function_call","name":"shell","call_id":"a",
                       "arguments":args.to_string(),"status":"completed"}],
            "usage":{"input_tokens":10,"output_tokens":2}
        }),
        Protocol::Gemini => json!({
            "candidates":[{"finishReason":"STOP","content":{"role":"model",
                "parts":[{"functionCall":{"name":"shell","args":args,"id":"a"},
                          "thoughtSignature":"opaque"}]}}],
            "usageMetadata":{"promptTokenCount":10,"totalTokenCount":12}
        }),
    }
}

fn exchange(listener: &TcpListener, job: Job, body: &[u8]) -> Result<Reply, String> {
    thread::scope(|scope| {
        let task = scope.spawn(|| job.run(&AtomicBool::new(false)));
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(!task.is_finished(), "missing fixture request");
                    thread::yield_now();
                }
                Err(e) => panic!("{e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        let mut reader = BufReader::new(&socket);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
        }
        let len = headers
            .to_ascii_lowercase()
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        reader.read_exact(&mut vec![0; len]).unwrap();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        socket.write_all(body).unwrap();
        drop(socket);
        task.join().unwrap()
    })
}

#[test]
fn only_complete_calls_reach_review_or_run() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    for protocol in Protocol::ALL {
        let gateway = Gateway {
            protocol,
            port: listener.local_addr().unwrap().port(),
        };
        let bytes = serde_json::to_vec(&whole(protocol)).unwrap();
        for policy in [Policy::Manual, Policy::FullAccess] {
            for end in 0..=bytes.len() {
                let mut session = Session::new(dir.path().canonicalize().unwrap());
                session.model = gateway.model("fixture-1").unwrap();
                session.policy = policy;
                let job = session.submit("task".into(), Some(Consent::Api(gateway)));
                let next = session.receive(exchange(&listener, job, &bytes[..end]));
                let valid = end == bytes.len();
                let review = session.review().map(|r| (r.command.as_str(), r.timeout_s));
                assert_eq!(
                    review,
                    (valid && policy == Policy::Manual).then_some((COMMAND, 17)),
                    "{protocol:?} {policy:?} cut {end}"
                );
                let run = valid && policy == Policy::FullAccess;
                assert_eq!(next.as_ref().map(Job::running_shell), run.then_some(true));
                assert_eq!(session.history.iter().any(|e| e.role == Role::Command), run);
                // Only the original inference job may run. Drop any shell job here.
            }
        }
    }
}
