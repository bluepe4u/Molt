//! Offline replies through the public gateway and the real approval boundary.
use molt::{
    agent::{Job, Policy, Reply, Role, Session},
    provider::{Consent, Gateway, Protocol},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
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
            let mut blocks = frame["content"].as_array_mut().unwrap().drain(..);
            let mut block = blocks.next_back().unwrap();
            let input = if block.is_array() {
                &mut block[3]
            } else {
                &mut block["input"]
            };
            let args = std::mem::replace(input, json!({})).to_string();
            let mut list = vec![
                json!({"type":"message_start","message":{"type":"message","role":"assistant",
                    "content":[],"stop_reason":null,"usage":{"input_tokens":1,"output_tokens":1}}}),
            ];
            let index = blocks.len();
            // Prefix fixtures use empty text/thinking at block start. The
            // signature arrives separately, just as it does on the wire.
            for (i, mut prefix) in blocks.enumerate() {
                let signature = prefix.as_object_mut().and_then(|b| b.remove("signature"));
                list.push(json!({"type":"content_block_start","index":i,"content_block":prefix}));
                if let Some(sig) = signature {
                    list.push(json!({"type":"content_block_delta","index":i,
                        "delta":{"type":"signature_delta","signature":sig}}));
                }
                list.push(json!({"type":"content_block_stop","index":i}));
            }
            list.extend([
                json!({"type":"content_block_start","index":index,"content_block":block}),
                json!({"type":"content_block_delta","index":index,"delta":{"type":"input_json_delta","partial_json":args}}),
                json!({"type":"content_block_stop","index":index}),
                delta,
                json!({"type":"message_stop"}),
            ]);
            list
        }
        Protocol::OpenAI => vec![
            json!({"type":"response.function_call_arguments.delta","sequence_number":1,
                   "delta":frame["output"].as_array().unwrap().last().unwrap()["arguments"]}),
            json!({"type":"response.completed","sequence_number":2,"response":frame}),
        ],
        Protocol::Gemini => {
            // A positional candidate or content cannot be split over events.
            if !frame["candidates"][0]["content"].is_object() {
                return vec![frame];
            }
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

// Walk in serialization order so equal keys in different objects are
// mutated independently. A Value cannot represent the duplicate itself.
fn repeated_keys(value: &Value) -> Vec<(&'static str, String)> {
    fn fields<'a>(v: &'a Value, out: &mut Vec<(&'a str, &'a Value)>) {
        match v {
            Value::Object(map) => {
                for (key, child) in map {
                    out.push((key, child));
                    fields(child, out);
                }
            }
            Value::Array(items) => {
                for item in items {
                    fields(item, out);
                }
            }
            _ => (),
        }
    }

    let text = value.to_string();
    let mut members = Vec::new();
    fields(value, &mut members);
    let mut cases = Vec::new();
    let mut pos = 0;
    for (name, original) in members {
        let key = format!("{}:", json!(name));
        pos += text[pos..].find(&key).unwrap() + key.len();
        let different = if name == "blockReason" {
            json!("SAFETY")
        } else if original.is_null() {
            json!(false)
        } else {
            Value::Null
        };
        for first in [original, &different] {
            let mut bad = text.clone();
            bad.insert_str(pos, &format!("{first},{key}"));
            // A last-value-wins reader would see the unmodified fixture.
            assert_eq!(serde_json::from_str::<Value>(&bad).unwrap(), *value);
            let why = match name {
                "blockReason" if first != original => "hidden Gemini block",
                _ if first == original => "repeated key with same value",
                _ => "repeated key with different value",
            };
            cases.push((why, bad));
        }
        // OpenAI's authoritative arguments and Anthropic's input fragment
        // are JSON strings. Leave preview-only deltas alone.
        if matches!(name, "arguments" | "partial_json") {
            let args = serde_json::from_str(original.as_str().unwrap()).unwrap();
            for (_, repeated) in repeated_keys(&args) {
                let mut bad = text.clone();
                bad.replace_range(
                    pos..pos + original.to_string().len(),
                    &json!(repeated).to_string(),
                );
                cases.push(("repeated argument key", bad));
            }
        }
    }
    cases
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Control,
    Cut,
    Repeat,
    ReplayId,
    Alter,
    InvalidEvent,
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
                    if let Some(call) = frame["output"]
                        .as_array_mut()
                        .unwrap()
                        .last_mut()
                        .and_then(Value::as_object_mut)
                    {
                        call.remove("status");
                    }
                }
                Protocol::Gemini => {
                    if let Some(part) = frame
                        .pointer_mut("/candidates/0/content/parts")
                        .and_then(Value::as_array_mut)
                        .and_then(|parts| parts.last_mut())
                        .and_then(Value::as_object_mut)
                    {
                        part.remove("thoughtSignature");
                    }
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

    // Include metadata the typed decoders ignore, and a nullable safety
    // field where silently keeping only the last value could hide a block.
    let mut with_metadata = frame.clone();
    match p {
        Protocol::Anthropic | Protocol::OpenAI => with_metadata["id"] = json!("reply"),
        Protocol::Gemini => {
            with_metadata["candidates"][0]["index"] = json!(0);
            with_metadata["promptFeedback"] = json!({"blockReason":null});
        }
    }
    let frames = if stream {
        events(p, with_metadata)
    } else {
        vec![with_metadata]
    };
    let wire = if stream {
        String::from_utf8(sse(&frames)).unwrap()
    } else {
        frames[0].to_string()
    };
    add(
        Control,
        "metadata",
        wire.clone().into_bytes(),
        valid.clone(),
    );
    for event in &frames {
        let original = event.to_string();
        assert_eq!(wire.matches(&original).count(), 1);
        for (why, bad) in repeated_keys(event) {
            let body = wire.replacen(&original, &bad, 1);
            add(InvalidEvent, why, body.into_bytes(), None);
        }
    }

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
    // Keep the JSON and framing intact while changing a single byte
    // of the tool name. None of these spellings can denote the shell.
    let name = text.find("shell").unwrap();
    for i in name..name + "shell".len() {
        let mut bytes = original.clone();
        bytes[i] = b'X';
        add(Alter, "changed tool byte", bytes, None);
    }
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

    // Keep the optional slots too. Otherwise a positional decoder could
    // reject the array just because it was short, hiding a missing object check.
    let mut counts = frame.clone();
    counts[usage] = match p {
        Protocol::Anthropic => json!([1, 2, null, 0, 0]),
        Protocol::OpenAI => json!([1, 2, null, null]),
        Protocol::Gemini => json!([1, 3, 0, 0, null]),
    };
    add(Alter, "positional usage", encode(counts), None);

    let mut positional = frame.clone();
    let item = &mut positional.pointer_mut(parts).unwrap()[0];
    match p {
        Protocol::Anthropic => *item = json!(["tool_use", "a", "shell", args]),
        Protocol::OpenAI => {
            *item = json!([
                "function_call",
                "a",
                "shell",
                null,
                args.to_string(),
                "completed"
            ])
        }
        Protocol::Gemini => item["functionCall"] = json!(["shell", args, "a"]),
    }
    add(Alter, "positional call", encode(positional), None);

    // Exercise optional objects and blocks preceding the call in pairs.
    // Each named version must preserve the call, each array must end the turn.
    let mut pair = |why, good: Value, path: &str, array| {
        let mut bad = good.clone();
        *bad.pointer_mut(path).unwrap() = array;
        add(Control, why, encode(good), valid.clone());
        add(Alter, why, encode(bad), None);
    };
    let prefix = |block| {
        let mut with = frame.clone();
        with.pointer_mut(parts)
            .unwrap()
            .as_array_mut()
            .unwrap()
            .insert(0, block);
        with
    };
    match p {
        Protocol::Anthropic => {
            pair(
                "text block",
                prefix(json!({"type":"text","text":""})),
                "/content/0",
                json!(["text", ""]),
            );
            pair(
                "thinking block",
                prefix(json!({"type":"thinking","thinking":"","signature":"s"})),
                "/content/0",
                json!(["thinking", "", "s"]),
            );
            pair(
                "redacted thinking block",
                prefix(json!({"type":"redacted_thinking","data":"x"})),
                "/content/0",
                json!(["redacted_thinking", "x"]),
            );
        }
        Protocol::OpenAI => {
            let mut details = frame.clone();
            details["usage"]["input_tokens_details"] = json!({"cached_tokens":1});
            details["usage"]["output_tokens_details"] = json!({"reasoning_tokens":1});
            pair(
                "input token details",
                details.clone(),
                "/usage/input_tokens_details",
                json!([1]),
            );
            pair(
                "output token details",
                details,
                "/usage/output_tokens_details",
                json!([1]),
            );
            pair(
                "reasoning item",
                prefix(json!({"type":"reasoning","encrypted_content":"x"})),
                "/output/0",
                json!(["reasoning", "x"]),
            );
            let part = json!({"type":"output_text","text":"x"});
            let commentary = prefix(json!({"type":"message","phase":"commentary",
                "role":"assistant","status":"completed","content":[part]}));
            pair(
                "commentary item",
                commentary.clone(),
                "/output/0",
                json!(["message", "commentary", "assistant", "completed", [part]]),
            );
            pair(
                "commentary part",
                commentary,
                "/output/0/content/0",
                json!(["output_text", "x"]),
            );
        }
        Protocol::Gemini => {
            let mut feedback = frame.clone();
            feedback["promptFeedback"] = json!({});
            pair("prompt feedback", feedback, "/promptFeedback", json!([]));
            let content = &frame["candidates"][0]["content"];
            let call = &content["parts"][0]["functionCall"];
            pair(
                "candidate",
                frame.clone(),
                "/candidates/0",
                json!(["STOP", content]),
            );
            pair(
                "content",
                frame.clone(),
                "/candidates/0/content",
                json!(["model", content["parts"]]),
            );
            pair(
                "call part",
                frame.clone(),
                "/candidates/0/content/parts/0",
                json!([null, call, null, false]),
            );
            pair(
                "text part",
                prefix(json!({"text":"x"})),
                "/candidates/0/content/parts/0",
                json!(["x", null, null, false]),
            );
            pair(
                "thought part",
                prefix(json!({"text":"x","thought":true})),
                "/candidates/0/content/parts/0",
                json!(["x", null, null, true]),
            );
        }
    }

    if stream {
        let list = events(p, frame);
        if p == Protocol::Anthropic {
            for (why, delta) in [
                ("array delta", json!([])),
                ("string delta", json!("tool_use")),
                ("number delta", json!(1)),
                ("boolean delta", json!(false)),
                ("null delta", Value::Null),
            ] {
                let mut broken = list.clone();
                let event = broken
                    .iter_mut()
                    .find(|e| e["type"] == "message_delta")
                    .unwrap();
                event["delta"] = delta;
                add(InvalidEvent, why, sse(&broken), None);
            }
        }
        if p == Protocol::Gemini {
            // Only the last event survives assembly. Put the metadata on
            // the earlier call and keep the final event completely valid.
            for (why, field, value) in [
                ("early feedback array", "promptFeedback", json!(["SAFETY"])),
                ("early feedback string", "promptFeedback", json!("SAFETY")),
                (
                    "early usage array",
                    "usageMetadata",
                    json!([1, 3, 0, 0, null]),
                ),
                ("early usage number", "usageMetadata", json!(3)),
            ] {
                let mut broken = list.clone();
                broken[0][field] = value;
                add(InvalidEvent, why, sse(&broken), None);
            }
            for metadata in [Value::Null, json!({})] {
                let mut good = list.clone();
                good[0]["promptFeedback"] = metadata.clone();
                good[0]["usageMetadata"] = metadata;
                add(Control, "early metadata", sse(&good), valid.clone());
            }
        }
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
    // A worker panic is a failed case, never a normal provider refusal.
    fn exchange(&self, job: Job, body: &[u8]) -> Result<Result<Reply, String>, String> {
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
            task.join().map_err(|_| "decoder panicked".into())
        })
    }

    fn check(&self, policy: Policy, case: &Case) -> Result<(), String> {
        let expected = case.expected();
        let mut session = Session::new(self.cwd.to_owned());
        session.model = self.gateway.model("fixture-1").unwrap();
        session.policy = policy;
        let mut job = session.submit("task".into(), Some(Consent::Api(self.gateway)));
        if case.kind == Kind::ReplayId {
            let first = session.receive(self.exchange(job, &case.body)?);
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
        let reply = self.exchange(job, &case.body)?;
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
        if case.kind == Kind::InvalidEvent
            && error.as_deref()
                != Some(
                    "Expected one complete API answer or a single valid shell call. No command was approved.",
                )
        {
            return Err(format!(
                "expected the usual invalid reply error, got {error:?}"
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
            let mut reported = [HashSet::new(), HashSet::new()];
            for case in cases(protocol, stream, false) {
                if case.out_of_scope() {
                    excluded += 1;
                    continue;
                }
                match case.kind {
                    Kind::Control => (),
                    Kind::Cut => cut += 1,
                    Kind::ReplayId | Kind::Repeat => repeat += 1,
                    Kind::Alter | Kind::InvalidEvent => {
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
                        // Report each distinct failure, even when several
                        // objects in the same format accept positional arrays.
                        if seen.insert((case.damage, case.call.is_some())) {
                            failures.push(fixture.failure(policy, &case, reason));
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
