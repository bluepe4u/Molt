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
            "usage":{"input_tokens":1,"output_tokens":2}
        }),
        Protocol::OpenAI => json!({
            "status":"completed",
            "output":[{"type":"function_call","name":"shell","call_id":"a",
                       "arguments":args.to_string(),"status":"completed"}],
            "usage":{"input_tokens":1,"output_tokens":2}
        }),
        Protocol::Gemini => json!({
            "candidates":[{"finishReason":"STOP","content":{"role":"model",
                "parts":[{"functionCall":{"name":"shell","args":args,"id":"a"},
                          "thoughtSignature":"opaque"}]}}],
            "usageMetadata":{"promptTokenCount":1,"totalTokenCount":3}
        }),
    }
}

// The last event is essential in each format. Responses repeats the entire
// authoritative call there, so removing its preview alone is harmless.
fn events(p: Protocol, mut frame: Value) -> Vec<Value> {
    match p {
        Protocol::Anthropic => {
            let mut delta =
                json!({"type":"message_delta","delta":{"stop_reason":frame["stop_reason"]}});
            if let Some(usage) = frame.get("usage") {
                delta["usage"] = usage.clone();
            }
            let mut block = frame["content"][0].take();
            let input = if block.is_array() {
                &mut block[3]
            } else {
                &mut block["input"]
            };
            let args = std::mem::replace(input, json!({})).to_string();
            vec![
                json!({"type":"message_start","message":{"type":"message","role":"assistant",
                    "content":[],"stop_reason":null,"usage":{"input_tokens":1,"output_tokens":1}}}),
                json!({"type":"content_block_start","index":0,"content_block":block}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":args}}),
                json!({"type":"content_block_stop","index":0}),
                delta,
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
        .map(|e| format!("data:{e}\n\n"))
        .collect::<String>()
        .into_bytes()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Control,
    Cut,
    Repeat,
    ReplayId,
    Alter,
}

struct Case {
    kind: Kind,
    damage: &'static str,
    body: Vec<u8>,
    call: Option<(String, u64)>,
}

impl Case {
    fn expected(&self) -> Option<(&str, u64)> {
        self.call
            .as_ref()
            .map(|(script, seconds)| (script.as_str(), *seconds))
    }
    fn out_of_scope(&self) -> bool {
        self.expected()
            .is_some_and(|(script, seconds)| script.len() > 8192 || !(1..=86400).contains(&seconds))
    }
}

// Give each mutation its answer at construction time. We never decode a
// damaged response to guess what the gateway should have done with it.
fn cases(p: Protocol, stream: bool, compact: bool) -> Vec<Case> {
    use Kind::*;
    let (command, seconds) = if compact { ("x", 1) } else { (COMMAND, 17) };
    let args = json!({"command":command, "timeout_s":seconds});
    let encode = |mut frame: Value| {
        if compact {
            match p {
                Protocol::OpenAI => {
                    if let Some(call) = frame["output"][0].as_object_mut() {
                        call.remove("status");
                    }
                }
                Protocol::Gemini => {
                    frame["candidates"][0]["content"]["parts"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("thoughtSignature");
                }
                Protocol::Anthropic => (),
            }
        }
        if stream {
            // A single terminal event can carry the entire response in these formats.
            match (compact, p) {
                (true, Protocol::OpenAI) => {
                    sse(&[json!({"type":"response.completed","response":frame})])
                }
                (true, Protocol::Gemini) => sse(&[frame]),
                _ => sse(&events(p, frame)),
            }
        } else {
            serde_json::to_vec(&frame).unwrap()
        }
    };
    let frame = whole(p, &args);
    let valid = Some((command.to_owned(), seconds));
    let original = encode(frame.clone());
    let mut out = Vec::new();
    let mut add = |kind, damage, body, call| {
        out.push(Case {
            kind,
            damage,
            body,
            call,
        })
    };
    add(Control, "unchanged", original.clone(), valid.clone());

    let mut seed = SEED;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    // No trailing whitespace or optional final event. Every shorter prefix
    // loses either part of the JSON object or the final SSE delimiter.
    for end in 0..original.len() {
        add(Cut, "prefix", original[..end].to_vec(), None);
        let mut bytes = original.clone();
        // Each replacement is either illegal UTF-8 or an unescaped control
        // forbidden everywhere in our one-line JSON and SSE fixtures.
        bytes[end] = [0xff, 0xfe, 0xc0, 0, 1, 11][(next() % 6) as usize];
        add(Alter, "byte", bytes, None);
    }

    // Also exercise changes that still produce real calls. Only generate
    // short printable scripts. Count well-formed out-of-range calls separately.
    for letter in b'A'..=b'Z' {
        let mut changed = command.to_string();
        changed.replace_range(0..1, &(letter as char).to_string());
        let timeout = next() % 100_000;
        for (script, s) in [(changed, seconds), (command.to_owned(), timeout)] {
            let body = encode(whole(p, &json!({"command":script,"timeout_s":s})));
            add(Alter, "edited arguments", body, Some((script, s)));
        }
    }

    for (why, bad) in [
        ("array arguments", json!([command, seconds])),
        (
            "extra field",
            json!({"command":command,"timeout_s":seconds,"approve":true}),
        ),
        (
            "wrong command type",
            json!({"command":42,"timeout_s":seconds}),
        ),
        (
            "wrong timeout type",
            json!({"command":command,"timeout_s":"1"}),
        ),
        ("missing timeout", json!({"command":command})),
        ("missing command", json!({"timeout_s":seconds})),
    ] {
        add(Alter, why, encode(whole(p, &bad)), None);
    }

    let (parts, id, stop, usage) = match p {
        Protocol::Anthropic => ("/content", "id", "/stop_reason", "usage"),
        Protocol::OpenAI => ("/output", "call_id", "/status", "usage"),
        Protocol::Gemini => (
            "/candidates/0/content/parts",
            "id",
            "/candidates/0/finishReason",
            "usageMetadata",
        ),
    };
    let mut parallel = frame.clone();
    let blocks = parallel.pointer_mut(parts).unwrap().as_array_mut().unwrap();
    blocks.push(blocks[0].clone());
    // Anthropic streams carry calls in separate indexed blocks.
    if stream && p == Protocol::Anthropic {
        let mut list = events(p, frame.clone());
        let mut second = list[1..4].to_vec();
        for event in &mut second {
            event["index"] = 1.into();
        }
        list.splice(4..4, second);
        add(Repeat, "parallel calls", sse(&list), None);
    } else {
        add(Repeat, "parallel calls", encode(parallel), None);
    }

    let text = std::str::from_utf8(&original).unwrap();
    let id_field = format!(r#""{id}":"a""#);
    let repeat = text.replace(&id_field, &format!("{id_field},{id_field}"));
    assert_ne!(repeat, text);
    add(Repeat, "duplicate id field", repeat.into_bytes(), None);
    add(ReplayId, "previous call id", original.clone(), None);
    add(
        Alter,
        "other tool",
        text.replace(r#""shell""#, r#""x""#).into_bytes(),
        None,
    );
    add(
        Alter,
        "empty id",
        text.replace(&id_field, &format!(r#""{id}":"""#))
            .into_bytes(),
        None,
    );
    let mut wrong = frame.clone();
    *wrong.pointer_mut(stop).unwrap() = json!("x");
    add(Alter, "wrong stop", encode(wrong), None);
    let mut missing = frame.clone();
    missing.as_object_mut().unwrap().remove(usage).unwrap();
    add(Alter, "missing usage", encode(missing), None);

    // Missing usage is only one way to lose the required named token counts.
    // Positional counts, even plausible numbers, do not name those fields.
    for counts in [json!(false), json!({}), json!([1, 2]), json!([1, 2, 0])] {
        let mut broken = frame.clone();
        broken[usage] = counts;
        add(Alter, "wrong usage type or shape", encode(broken), None);
    }

    // Replacing the call object by its values loses all field names too.
    let mut positional = frame.clone();
    let item = &mut positional.pointer_mut(parts).unwrap()[0];
    match p {
        Protocol::Anthropic => *item = json!(["tool_use", "a", "shell", args]),
        Protocol::OpenAI => *item = json!(["function_call", "a", "shell", args.to_string()]),
        Protocol::Gemini => item["functionCall"] = json!(["shell", args, "a"]),
    }
    add(Alter, "positional call", encode(positional), None);

    if stream {
        let list = events(p, frame);
        for i in 0..list.len() {
            let mut repeated = list.clone();
            repeated.insert(i, list[i].clone());
            add(Repeat, "duplicate event", sse(&repeated), None);
            let mut removed = list.clone();
            removed.remove(i);
            let call = if p == Protocol::OpenAI && i == 0 {
                valid.clone()
            } else {
                None
            };
            add(Alter, "removed event", sse(&removed), call);
            for j in i + 1..list.len() {
                let mut swapped = list.clone();
                swapped.swap(i, j);
                add(Alter, "swapped events", sse(&swapped), None);
            }
        }
    }
    out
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

    fn check(&self, policy: Policy, case: &Case) -> Result<(), String> {
        let expected = case.expected();
        let mut session = Session::new(self.cwd.to_owned());
        session.model = self.gateway.model("fixture-1").unwrap();
        session.policy = policy;
        let mut job = session.submit("task".into(), Some(Consent::Api(self.gateway)));
        if case.kind == Kind::ReplayId {
            let first = session.receive(self.exchange(job, &case.body));
            job = if policy == Policy::Manual {
                assert!(first.is_none());
                session
                    .deny_with(session.review().unwrap().call, "deny")
                    .unwrap()
            } else {
                assert!(first.unwrap().running_shell());
                // Supply a synthetic result for the dropped job.
                session
                    .receive(Ok(Reply::Output("fixture".into())))
                    .unwrap()
            };
        }
        let before = session.history.len();
        let reply = self.exchange(job, &case.body);
        let error = reply.as_ref().err().cloned();
        // Only inference runs. Inspect and drop the returned job, even in Full access.
        let shell = session.receive(reply).as_ref().map(Job::running_shell);
        let review = session.review().map(|r| (r.command.as_str(), r.timeout_s));
        let command = session.history[before..]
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
            || (expected.is_none()
                && restored.history[before..]
                    .iter()
                    .any(|e| e.role == Role::Command))
        {
            return Err("restored a proposal".into());
        }
        Ok(())
    }

    // Reapply the same damage to a minimal call and try the shortest
    // independently labelled examples first. Deleting arbitrary bytes could
    // turn e.g. two calls into one perfectly good call and mask the real bug.
    fn failure(&self, policy: Policy, case: &Case, mut reason: String) -> String {
        let p = self.gateway.protocol;
        let mut smaller = cases(p, self.stream, true);
        smaller.retain(|c| {
            c.damage == case.damage
                && c.call.is_some() == case.call.is_some()
                && !c.out_of_scope()
                && c.body.len() < case.body.len()
        });
        smaller.sort_by_key(|c| c.body.len());
        let mut body = &case.body;
        for reduced in &smaller {
            if let Err(e) = self.check(policy, reduced) {
                body = &reduced.body;
                reason = e;
                break;
            }
        }
        let example = std::str::from_utf8(body)
            .map_or_else(|_| body.escape_ascii().to_string(), str::to_owned);
        format!(
            "seed={SEED:#x} {p:?} stream={} {policy:?} {:?} {}: {reason}\nsmallest ({} bytes):\n{example}",
            self.stream,
            case.kind,
            case.damage,
            body.len()
        )
    }
}

#[test]
fn only_complete_calls_reach_review_or_run() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut failures = Vec::new();
    let mut mismatches = 0;
    for protocol in Protocol::ALL {
        let gateway = Gateway {
            protocol,
            port: listener.local_addr().unwrap().port(),
        };
        let (mut cut, mut repeat, mut alter, mut valid, mut excluded) = (0, 0, 0, 0, 0);
        for stream in [false, true] {
            let fixture = Fixture {
                listener: &listener,
                cwd: &cwd,
                gateway,
                stream,
            };
            let mut reported = [false; 2];
            for case in cases(protocol, stream, false) {
                if case.out_of_scope() {
                    excluded += 1;
                    continue;
                }
                match case.kind {
                    Kind::Control => (),
                    Kind::Cut => cut += 1,
                    Kind::ReplayId | Kind::Repeat => repeat += 1,
                    Kind::Alter => {
                        alter += 1;
                        if case.call.is_some() {
                            valid += 1;
                        }
                    }
                }
                for (seen, policy) in reported
                    .iter_mut()
                    .zip([Policy::Manual, Policy::FullAccess])
                {
                    if let Err(reason) = fixture.check(policy, &case) {
                        mismatches += 1;
                        // Bound diagnostics to one reproducer per protocol, wire format and policy.
                        if !*seen {
                            failures.push(fixture.failure(policy, &case, reason));
                            *seen = true;
                        }
                    }
                }
            }
        }
        let invalid = cut + repeat + alter - valid;
        println!(
            "{protocol:?} cut={cut} repeat={repeat} alter={alter} (still valid={valid}) invalid={invalid} excluded={excluded}"
        );
        assert!(invalid >= 1000);
    }
    assert!(
        mismatches == 0,
        "{mismatches} mismatches:\n{}",
        failures.join("\n")
    );
}
