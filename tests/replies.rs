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

const SEED: u64 = 0x34_5eed;

fn whole(p: Protocol, args: &Value) -> Value {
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

// The last event is essential in each format. Responses repeats the entire
// authoritative call there, so removing its preview alone is harmless.
fn events(p: Protocol, mut frame: Value) -> Vec<Value> {
    match p {
        Protocol::Anthropic => {
            let mut block = frame["content"][0].take();
            let args = block["input"].to_string();
            block["input"] = json!({});
            vec![
                json!({"type":"message_start","message":{"type":"message","role":"assistant",
                    "content":[],"stop_reason":null,"usage":{"input_tokens":10,"output_tokens":1}}}),
                json!({"type":"content_block_start","index":0,"content_block":block}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":args}}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"message_delta","delta":{"stop_reason":frame["stop_reason"]},"usage":{"output_tokens":2}}),
                json!({"type":"message_stop"}),
            ]
        }
        Protocol::OpenAI => vec![
            json!({"type":"response.function_call_arguments.delta","sequence_number":1,
                   "delta":frame["output"][0]["arguments"]}),
            json!({"type":"response.completed","sequence_number":2,"response":frame}),
        ],
        Protocol::Gemini => {
            let content = &mut frame["candidates"][0]["content"];
            let call = json!({"candidates":[{"content":content}]});
            content["parts"] = json!([]);
            vec![call, frame]
        }
    }
}

fn sse(events: &[Value]) -> Vec<u8> {
    events
        .iter()
        .map(|e| format!("data: {e}\n\n"))
        .collect::<String>()
        .into_bytes()
}

struct Fixture<'a> {
    listener: &'a TcpListener,
    cwd: &'a std::path::Path,
    gateway: Gateway,
    stream: bool,
}

impl Fixture<'_> {
    fn exchange(&self, job: Job, body: &[u8]) -> Result<Reply, String> {
        thread::scope(|scope| {
            assert!(!job.running_shell());
            let task = scope.spawn(|| {
                let stop = AtomicBool::new(false);
                if self.stream {
                    job.run_streaming(&stop, |_| {})
                } else {
                    job.run(&stop)
                }
            });
            let mut socket = loop {
                match self.listener.accept() {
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
            let mime = if self.stream {
                "text/event-stream"
            } else {
                "application/json"
            };
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            socket.write_all(body).unwrap();
            drop(socket);
            task.join().unwrap()
        })
    }

    fn check(
        &self,
        policy: Policy,
        body: &[u8],
        expected: Option<(&str, u64)>,
    ) -> Result<(), String> {
        let mut session = Session::new(self.cwd.to_owned());
        session.model = self.gateway.model("fixture-1").unwrap();
        session.policy = policy;
        let job = session.submit("task".into(), Some(Consent::Api(self.gateway)));
        let reply = self.exchange(job, body);
        let error = reply.as_ref().err().cloned();
        // Only inference runs. Inspect and drop the returned job, even in Full access.
        let shell = session.receive(reply).as_ref().map(Job::running_shell);
        let review = session.review().map(|r| (r.command.as_str(), r.timeout_s));
        let command = session
            .history
            .iter()
            .find(|e| e.role == Role::Command)
            .map(|e| e.text.as_str());
        let manual = policy == Policy::Manual;
        let run = expected.filter(|_| !manual);
        if review != expected.filter(|_| manual)
            || shell != run.map(|_| true)
            || command != run.map(|c| c.0)
        {
            return Err(format!(
                "expected {expected:?}, review={review:?} shell={shell:?} command={command:?} error={error:?}"
            ));
        }
        if expected.is_none() && session.fork().is_none() {
            return Err("turn still active".into());
        }
        let saved = serde_json::to_value(&session).unwrap();
        if saved.get("pending").is_some() || saved.get("judging").is_some() {
            return Err("saved a proposal".into());
        }
        let mut restored: Session = serde_json::from_value(saved).unwrap();
        restored.restored().unwrap();
        if restored.review().is_some()
            || restored.approve(1).is_some()
            || (expected.is_none() && restored.history.iter().any(|e| e.role == Role::Command))
        {
            return Err("restored a proposal".into());
        }
        Ok(())
    }
}

#[test]
fn only_complete_calls_reach_review_or_run() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    for protocol in Protocol::ALL {
        let gateway = Gateway {
            protocol,
            port: listener.local_addr().unwrap().port(),
        };
        let frame = whole(protocol, &json!({"command":COMMAND,"timeout_s":17}));
        for stream in [false, true] {
            let fixture = Fixture {
                listener: &listener,
                cwd: &cwd,
                gateway,
                stream,
            };
            let bytes = if stream {
                sse(&events(protocol, frame.clone()))
            } else {
                serde_json::to_vec(&frame).unwrap()
            };
            for end in (0..=bytes.len()).rev() {
                let expected = (end == bytes.len()).then_some((COMMAND, 17));
                for policy in [Policy::Manual, Policy::FullAccess] {
                    if let Err(reason) = fixture.check(policy, &bytes[..end], expected) {
                        panic!(
                            "seed={SEED:#x} {protocol:?} stream={stream} {policy:?} cut {end}: {reason}\n{:?}",
                            bytes[..end].escape_ascii().to_string()
                        );
                    }
                }
            }
            println!("{protocol:?} stream={stream} cut={}", bytes.len());
        }
    }
}
