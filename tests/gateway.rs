//! Public runner against disposable HTTP fixtures. Never contact an installed service.
use molt::{
    agent::{Delta, Job, Limits, Policy, Reply, Role, Session},
    provider::{Consent, Gateway, Protocol},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const MODEL: &str = "fixture-1";
const COMMAND: &str = "echo result-from-working-directory";
fn fixture(protocol: Protocol) -> (TcpListener, Gateway) {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let gateway = Gateway {
        protocol,
        port: listener.local_addr().unwrap().port(),
    };
    (listener, gateway)
}

// Accept at most one POST while running the actual provider job, supplying no keys.
fn send(
    listener: &TcpListener,
    g: Gateway,
    job: Job,
    status: u16,
    body: &str,
) -> (Result<Reply, String>, Value) {
    exchange(listener, g, job, status, body, None)
}

#[derive(Clone, Copy)]
enum Tail {
    Complete,
    Cancel,
    Stall,
    Trickle,
}

// If supplied, flush the first event and withhold the rest until the preview arrives.
fn exchange(
    listener: &TcpListener,
    g: Gateway,
    job: Job,
    status: u16,
    body: &str,
    live: Option<(&str, Tail)>,
) -> (Result<Reply, String>, Value) {
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let task = scope.spawn(|| {
            if live.is_some() {
                job.run_streaming(&stop, move |delta| {
                    if let Delta::Text(s) = delta {
                        tx.send(s.to_owned()).unwrap();
                    }
                })
            } else {
                job.run(&stop)
            }
        });
        let start = Instant::now();
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if task.is_finished() || start.elapsed() > Duration::from_secs(6) {
                        stop.store(true, Ordering::Relaxed);
                        panic!("Missing request: {:?}", task.join().unwrap().err());
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("{e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut read = BufReader::new(&stream);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert_ne!(read.read_line(&mut headers).unwrap(), 0);
        }
        let headers = headers.to_ascii_lowercase();
        let len = headers
            .lines()
            .find_map(|h| h.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        let mut bytes = vec![0; len];
        read.read_exact(&mut bytes).unwrap();
        if let Some((first, tail)) = live {
            assert!(headers.contains("accept: text/event-stream"));
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{first}",first.len()+body.len()).unwrap();
            if !first.is_empty() {
                stream.flush().unwrap();
                let preview = rx.recv_timeout(Duration::from_secs(4));
                if preview.is_err() {
                    stop.store(true, Ordering::Relaxed);
                }
                assert_eq!(preview.unwrap(), "hi 🦀");
                assert!(!task.is_finished());
            }
            match tail {
                Tail::Cancel => stop.store(true, Ordering::Relaxed),
                Tail::Complete => stream.write_all(body.as_bytes()).unwrap(),
                Tail::Stall => (), // keep the socket open without another byte
                Tail::Trickle => {
                    // One incomplete SSE event, arriving over more than a second.
                    for chunk in body.as_bytes().chunks(body.len().div_ceil(7)) {
                        thread::sleep(Duration::from_millis(200));
                        if task.is_finished() || stream.write_all(chunk).is_err() {
                            break;
                        }
                    }
                }
            }
        } else if status == 0 {
            stop.store(true, Ordering::Relaxed);
        } else {
            write!(stream,"HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\nLocation: /not-another-request\r\n\r\n{body}",body.len()).unwrap();
        }
        // Keep the socket open during cancellation so failure cannot be attributed to EOF.
        while !task.is_finished() {
            if start.elapsed() > Duration::from_secs(8) {
                stop.store(true, Ordering::Relaxed);
                panic!("HTTP fixture timed out");
            }
            thread::sleep(Duration::from_millis(5));
        }
        let result = task.join().unwrap();
        assert!(rx.try_recv().is_err(), "hidden or repeated deltas");
        let path = if live.is_some() {
            g.protocol.stream_path(MODEL)
        } else {
            g.protocol.path(MODEL)
        };
        assert!(headers.starts_with(&format!("post {} http/1.1\r\n", path.to_ascii_lowercase())));
        assert!(headers.contains("content-type: application/json"));
        assert!(!headers.contains("authorization:") && !headers.contains("api-key:"));
        assert_eq!(
            headers.contains("anthropic-version: 2023-06-01"),
            g.protocol == Protocol::Anthropic
        );
        assert!(listener.accept().is_err(), "no retry");
        (result, serde_json::from_slice(&bytes).unwrap())
    })
}

fn call(protocol: Protocol, id: &str) -> Value {
    let args = json!({"command":COMMAND,"timeout_s":10});
    match protocol {
        Protocol::Anthropic => {
            json!({"type":"message","role":"assistant","stop_reason":"tool_use","content":[{"type":"tool_use","name":"shell","id":id,"input":args}],"usage":{"input_tokens":7,"cache_read_input_tokens":3,"output_tokens":2}})
        }
        Protocol::OpenAI => {
            json!({"status":"completed","output":[{"type":"reasoning","encrypted_content":"opaque-reasoning"},{"type":"function_call","name":"shell","id":"not-call-id","call_id":id,"arguments":args.to_string(),"status":"completed"}],"usage":{"input_tokens":10,"output_tokens":2}})
        }
        Protocol::Gemini => {
            json!({"candidates":[{"finishReason":"STOP","content":{"role":"model","parts":[{"functionCall":{"name":"shell","args":args,"id":id},"thoughtSignature":"opaque-signature"}]}}],"usageMetadata":{"promptTokenCount":10,"totalTokenCount":12}})
        }
    }
}
fn answer(protocol: Protocol, text: &str) -> Value {
    match protocol {
        Protocol::Anthropic => {
            json!({"type":"message","role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":text}],"usage":{"input_tokens":10,"output_tokens":2}})
        }
        Protocol::OpenAI => {
            json!({"status":"completed","output":[{"type":"message","status":"completed","role":"assistant","content":[{"type":"output_text","text":text}]}],"usage":{"input_tokens":10,"output_tokens":2}})
        }
        Protocol::Gemini => {
            json!({"candidates":[{"finishReason":"STOP","content":{"role":"model","parts":[{"text":text}]}}],"usageMetadata":{"promptTokenCount":10,"totalTokenCount":12}})
        }
    }
}
fn runtime(message: &Value) -> bool {
    let text = message["content"].as_str();
    text.is_some_and(|t| t.starts_with("[Molt runtime]"))
}
/// Every status line in a request body, oldest first, whatever the wire format.
fn statuses(body: &Value) -> Vec<&str> {
    match body {
        Value::String(text) if text.starts_with("[Molt runtime]") => vec![text],
        Value::Array(items) => items.iter().flat_map(statuses).collect(),
        Value::Object(fields) => fields.values().flat_map(statuses).collect(),
        _ => Vec::new(),
    }
}
fn replay_output(protocol: Protocol, request: &Value, edited: bool) -> &str {
    // An approved edit adds one literal notice: before the call/result pair, or
    // after it for Claude, whose earlier messages never change.
    let offset = usize::from(edited);
    let output = match protocol {
        Protocol::Anthropic => {
            let all = request["messages"].as_array().unwrap();
            assert!(runtime(&all[1]) && runtime(all.last().unwrap()));
            assert_eq!(all.len(), 5 + offset);
            let m = &all[1..];
            assert_eq!(m[1]["content"][0]["input"]["command"], COMMAND);
            assert_eq!(m[1]["content"][0]["id"], "call-1");
            assert_eq!(m[2]["content"][0]["tool_use_id"], "call-1");
            &m[2]["content"][0]["content"]
        }
        Protocol::OpenAI => {
            let m = &request["input"].as_array().unwrap()[offset..];
            assert_eq!(request["store"], false);
            assert_eq!(m[1]["encrypted_content"], "opaque-reasoning");
            let args: Value = serde_json::from_str(m[2]["arguments"].as_str().unwrap()).unwrap();
            assert_eq!(args["command"], COMMAND);
            assert_eq!(m[2]["call_id"], "call-1");
            assert_eq!(m[3]["type"], "function_call_output");
            assert_eq!(m[3]["call_id"], "call-1");
            &m[3]["output"]
        }
        Protocol::Gemini => {
            let m = &request["contents"].as_array().unwrap()[offset..];
            assert_eq!(m[1]["parts"][0]["thoughtSignature"], "opaque-signature");
            assert_eq!(m[1]["parts"][0]["functionCall"]["args"]["command"], COMMAND);
            assert_eq!(m[1]["parts"][0]["functionCall"]["id"], "call-1");
            let result = &m[2]["parts"][0]["functionResponse"];
            assert_eq!(result["id"], "call-1");
            &result["response"]["output"]
        }
    };
    output.as_str().unwrap()
}

#[test]
fn native_results_keep_original_arguments_and_ids_after_feedback_or_editing() {
    for protocol in Protocol::ALL {
        for edited in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (listener, g) = fixture(protocol);
            let mut session = Session::new(tmp.path().canonicalize().unwrap());
            session.model = g.model(MODEL).unwrap();
            let job = session.submit("task".into(), Some(Consent::Api(g)));
            let (reply, _) = send(
                &listener,
                g,
                job,
                200,
                &call(protocol, "call-1").to_string(),
            );
            assert!(session.receive(reply).is_none());
            let follow = if edited {
                let fresh = session.edit(1, "echo replacement".into()).unwrap();
                assert!(session.approve(1).is_none());
                let job = session.approve(fresh).unwrap();
                session.receive(job.run(&AtomicBool::new(false))).unwrap()
            } else {
                session.deny_with(1, "read only").unwrap()
            };
            let (reply, request) = send(
                &listener,
                g,
                follow,
                200,
                &answer(protocol, "done").to_string(),
            );
            let output = replay_output(protocol, &request, edited);
            if edited {
                assert!(output.starts_with(
                    "The user edited the script before running it:\necho replacement\n"
                ));
                assert!(!output.contains("result-from-working-directory"));
            } else {
                assert_eq!(output, "Denied by the user: read only");
            }
            assert!(session.receive(reply).is_none());
            assert_eq!(session.history.last().unwrap().text, "done");
            assert!(!serde_json::to_string(&session).unwrap().contains("call-1"));
        }
    }
}

#[test]
fn native_round_trip_repeat_denial_and_restore() {
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(protocol);
        let mut session = Session::new(tmp.path().canonicalize().unwrap());
        session.model = g.model(MODEL).unwrap();
        let job = session.submit("task".into(), Some(Consent::Api(g)));
        let (reply, request) = send(
            &listener,
            g,
            job,
            200,
            &call(protocol, "call-1").to_string(),
        );
        let tools = request["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        let tool = if protocol == Protocol::Gemini {
            &tools[0]["functionDeclarations"][0]
        } else {
            assert_eq!(request["model"], MODEL);
            &tools[0]
        };
        assert_eq!(tool["name"], "shell");
        let parameters = match protocol {
            Protocol::Anthropic => "input_schema",
            Protocol::OpenAI => "parameters",
            Protocol::Gemini => "parametersJsonSchema",
        };
        assert_eq!(
            tool[parameters]["properties"]["timeout_s"]["maximum"],
            86400
        );
        assert!(session.receive(reply).is_none());
        assert_eq!(session.review().unwrap().command, COMMAND);
        assert_eq!(session.meter.context, 10);
        let job = session.approve(1).unwrap();
        assert!(session.approve(1).is_none());
        let follow = session.receive(job.run(&AtomicBool::new(false))).unwrap();
        let (reply, request) = send(
            &listener,
            g,
            follow,
            200,
            &call(protocol, "call-2").to_string(),
        );
        assert!(replay_output(protocol, &request, false).contains("result-from-working-directory"));
        assert!(session.receive(reply).is_none());
        assert_eq!(session.review().unwrap().command, COMMAND);
        assert!(session.approve(1).is_none());
        session.end("Denied".into());
        assert!(session.approve(2).is_none());
        assert_eq!(session.meter.tokens, 24);
        let saved = serde_json::to_string(&session).unwrap();
        for hidden in ["call-1", "call-2", "opaque-", "consent"] {
            assert!(!saved.contains(hidden));
        }
        let mut restored: Session = serde_json::from_str(&saved).unwrap();
        restored.restored().unwrap();
        assert!(restored.review().is_none());
        assert!(
            restored
                .submit("no consent".into(), None)
                .run(&AtomicBool::new(false))
                .is_err()
        );
        assert!(listener.accept().is_err());
        restored.policy = Policy::ChatOnly;
        let job = restored.submit("plan".into(), Some(Consent::Api(g)));
        let example = r#"{"molt":"shell","command":"echo text","timeout_s":10}"#;
        let (reply, request) = send(
            &listener,
            g,
            job,
            200,
            &answer(protocol, example).to_string(),
        );
        assert!(request.get("tools").is_none());
        assert!(!request.to_string().contains("call-1"));
        assert!(restored.receive(reply).is_none());
        assert!(restored.history.last().unwrap().role == Role::Assistant);
        assert_eq!(restored.history.last().unwrap().text, example);
        assert_eq!(restored.meter.tokens, 36);
    }
}
/// The status line goes out with every call, and Claude keeps the old ones, so
/// each byte is paid for many times. Raise this only for a field the model uses.
const STATUS_BYTES: usize = 160;
#[test]
fn the_status_line_stays_small_and_carries_no_billing_counters() {
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().canonicalize().unwrap();
        let (listener, g) = fixture(protocol);
        let mut session = Session::new(cwd.clone());
        session.model = g.model(MODEL).unwrap();
        // Counters from a long, priced chat must not reach the model or the size.
        session.meter.tokens = 9_876_543_210;
        session.meter.list_usd = Some(12.345678901234);
        session.meter.elapsed_s = 86_400;
        session.meter.details.equivalent_usd = 98.76543210987;
        let job = session.submit("inspect".into(), Some(Consent::Api(g)));
        let first = call(protocol, "call-1").to_string();
        let (reply, _) = send(&listener, g, job, 200, &first);
        assert!(session.receive(reply).is_none());
        let job = session.approve(1).unwrap();
        let follow = session.receive(job.run(&AtomicBool::new(false))).unwrap();
        let done = answer(protocol, "done").to_string();
        let (_, request) = send(&listener, g, follow, 200, &done);

        let line = *statuses(&request).last().unwrap();
        let mut status: Value =
            serde_json::from_str(line.strip_prefix("[Molt runtime] ").unwrap()).unwrap();
        assert_eq!(
            status,
            json!({
                "mode": "Manual",
                "native_reads": false,
                "shell": status["shell"],
                "cwd": cwd.to_str().unwrap(),
                "meter": {"context": 10},
                "calls_left": 30,
                "command_timeout_max_s": 86_400,
            })
        );
        // The folder and shell differ by machine, so they are not counted.
        status["cwd"] = "".into();
        status["shell"] = "".into();
        let size = format!("[Molt runtime] {status}").len();
        assert!(size <= STATUS_BYTES, "{size} bytes: {status}");

        // A chat saved before schema 1 still sends its summary.
        let mut old = serde_json::to_value(&session).unwrap();
        old["memory"] = "old summary".into();
        let mut old: Session = serde_json::from_value(old).unwrap();
        old.restored().unwrap();
        let job = old.submit("next".into(), Some(Consent::Api(g)));
        let (_, request) = send(&listener, g, job, 200, &done);
        let line = *statuses(&request).last().unwrap();
        assert!(line.contains(r#""memory":"old summary""#), "{line}");
    }
}
#[test]
fn http_errors_redirects_cancellation_and_bad_frames_stop_the_turn() {
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(protocol);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        let valid = call(protocol, "call-1").to_string();
        for (status, body) in [
            (302, valid.as_str()),
            (401, "private upstream diagnostic"),
            (200, "{bad frame"),
            (0, ""),
        ] {
            let job = s.submit("fail".into(), Some(Consent::Api(g)));
            let (reply, _) = send(&listener, g, job, status, body);
            let error = reply.err().expect("must reject");
            if status == 0 {
                assert!(error.contains("Stopped"));
            }
            assert!(!error.contains("private upstream diagnostic"));
            assert!(s.receive(Err(error)).is_none());
            assert!(s.review().is_none());
            assert_eq!(s.meter.calls, 0);
        }
    }
}
#[test]
fn changing_provider_or_port_never_reuses_authority() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path().canonicalize().unwrap());
    let (listener, g) = fixture(Protocol::Anthropic);
    let (_second_listener, other) = fixture(Protocol::OpenAI);
    s.model = g.model(MODEL).unwrap();
    assert!(!s.model.authorized(Some(Consent::Api(other))));
    s.submit("original".into(), Some(Consent::Api(g)));
    for next in [
        other,
        Gateway {
            protocol: Protocol::OpenAI,
            ..g
        },
        Gateway {
            port: other.port,
            ..g
        },
    ] {
        s.model = next.model(MODEL).unwrap();
        let job = s.submit("do not share".into(), Some(Consent::Api(next)));
        assert!(
            job.run_with(&AtomicBool::new(false), |_, _| panic!("changed route"))
                .is_err()
        );
    }
    assert_eq!(s.history.len(), 1);
    assert!(listener.accept().is_err());
}

#[test]
fn malformed_or_ambiguous_tool_calls_cannot_reach_review() {
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(protocol);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        let valid = call(protocol, "call-1");
        let (stop, usage, parts, args) = match protocol {
            Protocol::Anthropic => ("/stop_reason", "/usage", "/content", "/content/0/input"),
            Protocol::OpenAI => ("/status", "/usage", "/output", "/output/1/arguments"),
            Protocol::Gemini => (
                "/candidates/0/finishReason",
                "/usageMetadata",
                "/candidates/0/content/parts",
                "/candidates/0/content/parts/0/functionCall/args",
            ),
        };
        let mut incomplete = valid.clone();
        *incomplete.pointer_mut(stop).unwrap() = json!("incomplete");
        let mut missing = valid.clone();
        *missing.pointer_mut(usage).unwrap() = json!({});
        let mut parallel = valid.clone();
        let blocks = parallel.pointer_mut(parts).unwrap().as_array_mut().unwrap();
        blocks.push(blocks.last().unwrap().clone());
        let mut invalid = vec![
            incomplete,
            missing,
            parallel,
            call(protocol, ""),
            serde_json::from_str(&valid.to_string().replace("\"shell\"", "\"another_tool\""))
                .unwrap(),
        ];
        for bad in [
            json!([COMMAND, 10]),
            json!({"command":COMMAND,"timeout_s":2,"approve":true}),
            json!({"command":COMMAND,"timeout_s":"10"}),
        ] {
            let mut frame = valid.clone();
            *frame.pointer_mut(args).unwrap() = if protocol == Protocol::OpenAI {
                Value::String(bad.to_string())
            } else {
                bad
            };
            invalid.push(frame);
        }
        for frame in invalid {
            let job = s.submit("malformed".into(), Some(Consent::Api(g)));
            let (reply, _) = send(&listener, g, job, 200, &frame.to_string());
            assert!(reply.is_err(), "accepted {frame}");
            assert!(s.receive(reply).is_none());
            assert!(s.review().is_none());
        }
    }
}

#[test]
fn plan_returns_native_results_but_reusing_the_same_id_fails() {
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(protocol);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        s.policy = Policy::Plan;
        let job = s.submit("inspect".into(), Some(Consent::Api(g)));
        let frame = call(protocol, "identical")
            .to_string()
            .replace(COMMAND, "pwd");
        let (reply, _) = send(&listener, g, job, 200, &frame);
        let inspect = s.receive(reply).unwrap();
        assert!(!inspect.running_shell());
        let next = s.receive(inspect.run(&AtomicBool::new(false))).unwrap();
        let (reply, request) = send(&listener, g, next, 200, &frame);
        assert_eq!(request.to_string().matches("identical").count(), 2);
        assert!(reply.err().unwrap().contains("repeated"));
    }
}

#[test]
fn invalid_profile_or_changed_model_never_dispatches() {
    let tmp = tempfile::tempdir().unwrap();
    for protocol in Protocol::ALL {
        let g = Gateway {
            port: 8181,
            protocol,
        };
        for invalid in [
            "",
            "..",
            "a/b",
            "https://other",
            "name?x",
            "path#frag",
            "a\n",
            "sk-not-a-model",
            "AIza-not-a-model",
        ] {
            assert!(g.model(invalid).is_err());
        }
        assert!(Gateway { port: 0, ..g }.model(MODEL).is_err());
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        let job = s.submit("unconfirmed".into(), None);
        assert!(
            job.run_with(&AtomicBool::new(false), |_, _| panic!("missing consent"))
                .is_err()
        );
        assert!(s.history.is_empty());
        s.submit("turn".into(), Some(Consent::Api(g)));
        s.model = g.model("different-price").unwrap();
        let next = s.receive(Ok(Reply::Output("result".into()))).unwrap();
        assert!(
            next.run_with(&AtomicBool::new(false), |_, _| panic!("wrong model"))
                .is_err()
        );
    }
}

fn event(v: Value) -> String {
    format!("data: {v}\r\n\r\n")
}
fn streamed(p: Protocol, tool: bool) -> (String, String) {
    let frame = if tool {
        call(p, "call-1")
    } else {
        answer(p, "hi 🦀")
    };
    let (mut first, mut last) = (String::new(), String::new());
    match p {
        Protocol::Anthropic => {
            let mut start = frame.clone();
            start["stop_reason"] = Value::Null;
            start["content"] = json!([]);
            start["usage"]["output_tokens"] = 1.into();
            first += &event(json!({"type":"message_start","message":start}));
            let mut block = frame["content"][0].clone();
            let delta = if tool {
                block["input"] = json!({});
                json!({"type":"input_json_delta","partial_json":frame["content"][0]["input"].to_string()})
            } else {
                block["text"] = json!("");
                json!({"type":"text_delta","text":"hi 🦀"})
            };
            first += &event(json!({"type":"content_block_start","index":0,"content_block":block}));
            first += &event(json!({"type":"content_block_delta","index":0,"delta":delta}));
            last += &event(json!({"type":"content_block_stop","index":0}));
            last += &event(
                json!({"type":"message_delta","delta":{"stop_reason":frame["stop_reason"]},"usage":{"output_tokens":2}}),
            );
            last += &event(json!({"type":"message_stop"}));
        }
        Protocol::OpenAI => {
            first += &event(
                json!({"type":"response.output_item.added","item":{"type":"reasoning","encrypted_content":"hidden"}}),
            );
            first += &event(if tool {
                json!({"type":"response.function_call_arguments.delta","delta":"hidden"})
            } else {
                json!({"type":"response.output_text.delta","delta":"hi 🦀"})
            });
            last += &event(json!({"type":"response.completed","response":frame}));
        }
        Protocol::Gemini => {
            let mut stop = frame.clone();
            stop["candidates"][0]["content"]["parts"] = json!([]);
            if !tool {
                first += &event(
                    json!({"candidates":[{"content":{"role":"model","parts":[{"thought":true,"text":"hidden"}]}}]}),
                );
            }
            first += &event(json!({"candidates":[{"content":frame["candidates"][0]["content"]}]}));
            last += &event(stop);
        }
    }
    (first, last)
}
#[test]
fn live_api_previews_precede_eof_and_cancellation_wins() {
    for p in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(p);
        let (first, tail) = streamed(p, false);
        for cancel in [false, true] {
            let mut s = Session::new(tmp.path().canonicalize().unwrap());
            s.model = g.model(MODEL).unwrap();
            let job = s.submit("test".into(), Some(Consent::Api(g)));
            let (reply, body) = exchange(
                &listener,
                g,
                job,
                200,
                &tail,
                Some((&first, if cancel { Tail::Cancel } else { Tail::Complete })),
            );
            assert_eq!(
                body["stream"],
                if p == Protocol::Gemini {
                    Value::Null
                } else {
                    json!(true)
                }
            );
            if cancel {
                assert_eq!(reply.as_ref().err().unwrap(), "Stopped");
            }
            assert!(s.receive(reply).is_none());
            assert!(s.review().is_none());
            if cancel {
                assert_eq!(s.meter.calls, 0);
            } else {
                assert_eq!(s.history.last().unwrap().text, "hi 🦀");
                assert_eq!(s.meter.tokens, 12);
                assert_eq!(s.meter.calls, 1);
            }
        }
    }
}
#[test]
fn streamed_tools_require_clean_eof_usage_and_fresh_review() {
    for p in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(p);
        let (first, tail) = streamed(p, true);
        for (valid, body) in [
            (false, first.clone()),
            (false, format!("{first}{tail}{tail}")),
            (false, format!("{first}{tail}data: {{")),
            (true, format!("{first}{tail}")),
        ] {
            let mut s = Session::new(tmp.path().canonicalize().unwrap());
            s.model = g.model(MODEL).unwrap();
            let job = s.submit("test".into(), Some(Consent::Api(g)));
            let (reply, _) = exchange(&listener, g, job, 200, &body, Some(("", Tail::Complete)));
            assert_eq!(reply.is_ok(), valid, "{p:?} {:?}", reply.as_ref().err());
            assert!(s.receive(reply).is_none());
            if valid {
                assert_eq!(s.meter.tokens, 12);
                assert_eq!(s.review().unwrap().command, COMMAND);
                s.end("Denied".into());
            } else {
                assert_eq!(s.meter.calls, 0);
            }
            assert!(s.review().is_none() && s.approve(1).is_none());
        }
    }
}

#[test]
fn tool_free_auto_review_and_blocked_replay_stay_on_one_gateway() {
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(protocol);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        s.reviewer_id = Some(MODEL.into());
        s.boundaries.push("private boundary".into());
        s.policy = Policy::Auto;
        let job = s.submit(
            "task\nFile: other\n```\nnot-for-review\n```".into(),
            Some(Consent::Api(g)),
        );
        let (proposal, input) = send(
            &listener,
            g,
            job,
            200,
            &call(protocol, "call-1").to_string(),
        );
        assert!(!input.to_string().contains("private boundary"));
        let judge = s.receive(proposal).unwrap();
        let verdict = r#"{"verdict":"block","reason":"outside task"}"#;
        let (result, request) = send(
            &listener,
            g,
            judge,
            200,
            &answer(protocol, verdict).to_string(),
        );
        assert!(request.get("tools").is_none());
        let text = request.to_string();
        for forbidden in [
            "not-for-review",
            "MOLT_TRANSCRIPT",
            "opaque-",
            "call-1",
            "[Molt runtime]",
        ] {
            assert!(!text.contains(forbidden));
        }
        assert!(
            text.contains("independent shell reviewer")
                && text.contains("private boundary")
                && text.contains(COMMAND)
        );
        assert!(
            !text.contains("cache_control"),
            "a one-off review is not cached"
        );
        let follow = s.receive(result).unwrap();
        assert!(!follow.running_shell());
        let (result, replay) = send(
            &listener,
            g,
            follow,
            200,
            &answer(protocol, "done").to_string(),
        );
        assert!(!replay.to_string().contains("private boundary"));
        assert!(
            replay_output(protocol, &replay, false)
                .contains("Not run. Auto review blocked: outside task")
        );
        assert!(s.receive(result).is_none());
        assert_eq!(s.meter.details.review_calls, 1);
    }
}

const ASIDE: &str = r#"Checking. {"command":"rm aside","timeout_s":1}"#;
/// The same call with text before it, or after it when `late`.
fn with_text(p: Protocol, id: &str, late: bool) -> Value {
    let mut frame = call(p, id);
    let (parts, text) = match p {
        Protocol::Anthropic => ("/content", json!({"type":"text","text":ASIDE})),
        Protocol::OpenAI => (
            "/output",
            json!({"type":"message","status":"completed","role":"assistant","content":[{"type":"output_text","text":ASIDE}]}),
        ),
        Protocol::Gemini => ("/candidates/0/content/parts", json!({"text":ASIDE})),
    };
    let parts = frame.pointer_mut(parts).unwrap().as_array_mut().unwrap();
    let at = parts.len() - usize::from(!late);
    parts.insert(at, text);
    frame
}
#[test]
fn text_before_a_call_is_never_a_command_or_saved() {
    for p in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(p);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        let job = s.submit("task".into(), Some(Consent::Api(g)));
        let late = with_text(p, "call-1", true).to_string();
        let (reply, _) = send(&listener, g, job, 200, &late);
        assert!(reply.is_err(), "{p:?} accepted text after a call");
        assert!(s.receive(reply).is_none() && s.review().is_none());

        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        let job = s.submit("task".into(), Some(Consent::Api(g)));
        let frame = with_text(p, "call-1", false).to_string();
        let (reply, _) = send(&listener, g, job, 200, &frame);
        assert!(s.receive(reply).is_none());
        assert_eq!(s.review().unwrap().command, COMMAND);
        let job = s.approve(1).unwrap();
        let follow = s.receive(job.run(&AtomicBool::new(false))).unwrap();
        let done = answer(p, "done").to_string();
        let (reply, request) = send(&listener, g, follow, 200, &done);
        assert!(s.receive(reply).is_none());
        if p == Protocol::Anthropic {
            // Claude gets its own turn back unchanged and in order.
            let turn = &request["messages"][2]["content"];
            assert_eq!(turn[0], json!({"type":"text","text":ASIDE}));
            assert_eq!(turn[1]["id"], "call-1");
        } else {
            assert!(!request.to_string().contains("Checking."));
        }
        assert!(!serde_json::to_string(&s).unwrap().contains("Checking."));
    }
}
fn claude_stream(text: &str, partial: &str, stop: &str) -> String {
    [
        json!({"type":"message_start","message":{"type":"message","role":"assistant","content":[],"stop_reason":null,"usage":{"input_tokens":10,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"call-1","name":"shell","input":{}}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":partial}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"message_delta","delta":{"stop_reason":stop},"usage":{"output_tokens":2}}),
        json!({"type":"message_stop"}),
    ]
    .map(event)
    .concat()
}
fn stream_once(p: Protocol, first: &str, body: &str) -> (Result<Reply, String>, Session) {
    let tmp = tempfile::tempdir().unwrap();
    let (listener, g) = fixture(p);
    let mut s = Session::new(tmp.path().canonicalize().unwrap());
    s.model = g.model(MODEL).unwrap();
    let job = s.submit("task".into(), Some(Consent::Api(g)));
    let live = Some((first, Tail::Complete));
    (exchange(&listener, g, job, 200, body, live).0, s)
}
#[test]
fn streamed_text_before_a_call_reaches_review() {
    let args = json!({"command":COMMAND,"timeout_s":10}).to_string();
    let claude = claude_stream("hi 🦀", &args, "tool_use");
    let openai = event(json!({"type":"response.output_text.delta","delta":"hi 🦀"}))
        + &event(json!({"type":"response.function_call_arguments.delta","delta":"hidden"}))
        + &event(
            json!({"type":"response.completed","response":with_text(Protocol::OpenAI, "call-1", false)}),
        );
    let call = call(Protocol::Gemini, "call-1");
    let gemini =
        event(json!({"candidates":[{"content":{"role":"model","parts":[{"text":"hi 🦀"}]}}]}))
            + &event(call);
    for (p, body) in [
        (Protocol::Anthropic, claude),
        (Protocol::OpenAI, openai),
        (Protocol::Gemini, gemini),
    ] {
        // Send through the first text event, then wait for its preview.
        let split = body.find("🦀").unwrap();
        let split = split + body[split..].find("\r\n\r\n").unwrap() + 4;
        let (reply, mut s) = stream_once(p, &body[..split], &body[split..]);
        assert!(s.receive(reply).is_none());
        assert_eq!(s.review().unwrap().command, COMMAND, "{p:?}");
    }
}
#[test]
fn openai_keepalives_are_skipped_but_never_finish_a_reply() {
    let p = Protocol::OpenAI;
    // Keepalives count on their own, so their numbers repeat and run ahead.
    let alive = |n: u64| event(json!({"type":"keepalive","sequence_number":n}));
    let item = json!({"type":"response.output_item.added","item":{"type":"reasoning","encrypted_content":"hidden"},"sequence_number":1});
    let text = json!({"type":"response.output_text.delta","delta":"hi 🦀","sequence_number":2});
    let first = alive(9) + &event(item) + &alive(9) + &event(text);
    let tool = json!({"type":"response.function_call_arguments.delta","delta":"hidden","sequence_number":3});
    let done = json!({"type":"response.completed","response":with_text(p, "call-1", false),"sequence_number":4});
    let rest = event(tool) + &alive(0) + &event(done);
    let (reply, mut s) = stream_once(p, &first, &rest);
    assert!(s.receive(reply).is_none());
    assert_eq!(s.review().unwrap().command, COMMAND);
    let (reply, mut s) = stream_once(p, &first, &alive(10));
    assert!(reply.is_err());
    assert!(s.receive(reply).is_none() && s.review().is_none());
}
#[test]
fn cut_replies_say_so_and_never_reach_review() {
    let whole = json!({"command":COMMAND,"timeout_s":10}).to_string();
    let partial = &whole[..whole.len() / 2];
    for (args, stop, cut) in [
        (whole.as_str(), "max_tokens", true),
        (partial, "max_tokens", true),
        (partial, "tool_use", false),
    ] {
        let body = claude_stream("hi 🦀", args, stop);
        let split = body.find("🦀").unwrap();
        let split = split + body[split..].find("\r\n\r\n").unwrap() + 4;
        let (reply, mut s) = stream_once(Protocol::Anthropic, &body[..split], &body[split..]);
        assert_eq!(reply.as_ref().err().unwrap().contains("output limit"), cut);
        assert!(s.receive(reply).is_none() && s.review().is_none());
    }
    let tmp = tempfile::tempdir().unwrap();
    let (listener, g) = fixture(Protocol::Anthropic);
    let mut s = Session::new(tmp.path().canonicalize().unwrap());
    s.model = g.model(MODEL).unwrap();
    let mut frame = answer(Protocol::Anthropic, "half an ans");
    frame["stop_reason"] = "max_tokens".into();
    let job = s.submit("task".into(), Some(Consent::Api(g)));
    let (reply, _) = send(&listener, g, job, 200, &frame.to_string());
    assert!(reply.err().unwrap().contains("output limit"));
}
/// Remove cache markers. A marked string becomes a text block with equal content.
fn unmarked(message: &Value) -> Value {
    let mut m = message.clone();
    if let Some(text) = m["content"].as_str().map(str::to_owned) {
        m["content"] = json!([{"type":"text","text":text}]);
    }
    for block in m["content"].as_array_mut().unwrap() {
        block.as_object_mut().unwrap().remove("cache_control");
    }
    m
}
#[test]
fn claude_cache_markers_cover_only_the_stable_prefix() {
    for p in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(p);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        let mut job = s.submit("task".into(), Some(Consent::Api(g)));
        let mut requests = vec![];
        for id in ["call-1", "call-2", "call-3"] {
            let (reply, request) = send(&listener, g, job, 200, &call(p, id).to_string());
            assert!(s.receive(reply).is_none());
            let n = s.review().unwrap().call;
            let run = s.approve(n).unwrap();
            job = s.receive(run.run(&AtomicBool::new(false))).unwrap();
            requests.push(request);
        }
        if p != Protocol::Anthropic {
            assert!(
                requests
                    .iter()
                    .all(|r| !r.to_string().contains("cache_control"))
            );
            continue;
        }
        for r in &requests {
            assert_eq!(r.to_string().matches("cache_control").count(), 2);
            assert_eq!(r["system"][0]["cache_control"]["type"], "ephemeral");
            let [.., last, status] = r["messages"].as_array().unwrap().as_slice() else {
                panic!("history and status")
            };
            let block = last["content"].as_array().unwrap().last().unwrap();
            assert_eq!(block["cache_control"]["type"], "ephemeral");
            assert!(runtime(status));
        }
        for pair in requests.windows(2) {
            assert_eq!(pair[0]["system"], pair[1]["system"]);
            assert_eq!(pair[0]["tools"], pair[1]["tools"]);
            let old = pair[0]["messages"].as_array().unwrap();
            let new = pair[1]["messages"].as_array().unwrap();
            for (a, b) in old.iter().zip(new) {
                assert_eq!(
                    unmarked(a),
                    unmarked(b),
                    "history must stay a cached prefix"
                );
            }
        }
    }
}

#[cfg(unix)]
const REWRITE: &str =
    r#"printf '%s' '{"items":[{"role":"user","text":"short"}]}' > "$MOLT_TRANSCRIPT"; echo kept"#;
#[cfg(windows)]
const REWRITE: &str = r#"[System.IO.File]::WriteAllText($env:MOLT_TRANSCRIPT, '{"items":[{"role":"user","text":"short"}]}'); Write-Output kept"#;

/// Claude refuses signed thinking when anything before it changed. Compare every
/// returned signature with the request that produced it.
#[test]
fn claude_thinking_returns_only_after_the_messages_it_followed() {
    let p = Protocol::Anthropic;
    let tmp = tempfile::tempdir().unwrap();
    let (listener, g) = fixture(p);
    let mut s = Session::new(tmp.path().canonicalize().unwrap());
    s.model = g.model(MODEL).unwrap();
    let mut produced = std::collections::BTreeMap::new();
    let mut ask = |job: Job, id: &str, command: Option<&str>| {
        let think = json!({"type":"thinking","thinking":"","signature":id});
        let redacted = json!({"type":"redacted_thinking","data":format!("{id}-data")});
        let note = json!({"type":"text","text":format!("{id} note")});
        let mut frame = match command {
            Some(_) => call(p, id),
            None => answer(p, "done"),
        };
        if let Some(command) = command {
            frame["content"][0]["input"]["command"] = command.into();
        }
        let blocks = frame["content"].as_array_mut().unwrap();
        blocks.splice(0..0, [think, redacted, note]);
        let (reply, request) = send(&listener, g, job, 200, &frame.to_string());
        let messages = request["messages"].as_array().unwrap();
        let messages: Vec<_> = messages.iter().map(unmarked).collect();
        assert!(runtime(
            request["messages"].as_array().unwrap().last().unwrap()
        ));
        let mut kept = vec![];
        for (i, message) in messages.iter().enumerate() {
            let blocks = message["content"].as_array().unwrap();
            for block in blocks.iter().filter(|b| b["type"] == "thinking") {
                let signature = block["signature"].as_str().unwrap().to_owned();
                let (tools, before) = &produced[&signature];
                assert_eq!(*tools, request["tools"], "{signature}");
                assert_eq!(before, &messages[..i], "{signature}");
                assert_eq!(blocks[1]["data"], format!("{signature}-data"));
                kept.push(signature);
            }
        }
        // Text and the call itself always return, with or without thinking.
        let redacted = request.to_string().matches("redacted_thinking").count();
        assert_eq!(redacted, kept.len());
        produced.insert(id.to_owned(), (request["tools"].clone(), messages));
        (reply, kept, request)
    };
    let never = AtomicBool::new(false);

    let job = s.submit("task".into(), Some(Consent::Api(g)));
    let (reply, kept, _) = ask(job, "a", Some(COMMAND));
    assert!(s.receive(reply).is_none() && kept.is_empty());
    let n = s.review().unwrap().call;
    let run = s.approve(n).unwrap();
    let job = s.receive(run.run(&never)).unwrap();

    // A personal edit adds a notice, a denial and steering add their own text.
    let (reply, kept, _) = ask(job, "b", Some(COMMAND));
    assert!(s.receive(reply).is_none() && kept == ["a"]);
    let n = s.review().unwrap().call;
    let fresh = s.edit(n, "echo replacement".into()).unwrap();
    let run = s.approve(fresh).unwrap();
    let now = s.meter.calls;
    assert!(s.steer(now, "also this").unwrap().is_none());
    let job = s.receive(run.run(&never)).unwrap();
    let (reply, kept, request) = ask(job, "c", Some(COMMAND));
    assert_eq!(kept, ["a", "b"]);
    let text = request.to_string();
    let at = |part: &str| text.find(part).unwrap();
    assert!(at("echo replacement") < at("Script edited by the user."));
    assert!(at("Script edited by the user.") < at("also this"));
    assert!(s.receive(reply).is_none());
    let n = s.review().unwrap().call;
    let job = s.deny_with(n, "read only").unwrap();
    let (reply, kept, _) = ask(job, "d", None);
    assert!(s.receive(reply).is_none() && kept == ["a", "b", "c"]);

    // A later message keeps them too.
    let job = s.submit("next".into(), Some(Consent::Api(g)));
    let (reply, kept, _) = ask(job, "e", Some(REWRITE));
    assert!(s.receive(reply).is_none() && kept == ["a", "b", "c"]);

    // A rewrite keeps its own call and result, but not the thinking before it.
    let n = s.review().unwrap().call;
    let run = s.approve(n).unwrap();
    let job = s.receive(run.run(&never)).unwrap();
    let (reply, kept, request) = ask(job, "f", Some(COMMAND));
    assert!(s.receive(reply).is_none() && kept.is_empty());
    let messages = request["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0]["content"], "short");
    assert_eq!(messages[1]["content"][0]["text"], "e note");
    assert_eq!(messages[1]["content"][1]["id"], "e");
    assert_eq!(messages[2]["content"][0]["tool_use_id"], "e");
    let n = s.review().unwrap().call;
    let job = s.deny_with(n, "no").unwrap();
    let (reply, kept, _) = ask(job, "g", None);
    assert!(s.receive(reply).is_none() && kept == ["f"]);

    // The tool schema is part of what the thinking followed.
    for (limit, id, expected) in [(60, "h", &[][..]), (86_400, "i", &["f"][..])] {
        let limits = Limits {
            command_timeout_max_s: limit,
            ..Default::default()
        };
        let job = s.submit_with_limits("more".into(), "", Some(Consent::Api(g)), false, limits);
        let (reply, kept, _) = ask(job, id, None);
        assert!(s.receive(reply).is_none() && kept == expected);
    }
    let saved = serde_json::to_string(&s).unwrap();
    assert!(!saved.contains("[Molt runtime]") && !saved.contains("f-data"));
}

#[test]
fn idle_tracks_bytes_not_whole_events_and_total_is_absolute() {
    let p = Protocol::OpenAI;
    let (first, body) = streamed(p, false);
    for (tail, idle, total, expected) in [
        (Tail::Stall, 1, 5, Some("idle time limit")),
        (Tail::Trickle, 1, 5, None),
        (Tail::Trickle, 3, 1, Some("total time limit")),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(p);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        let limits = Limits {
            inference_idle_s: idle,
            inference_total_s: total,
            ..Default::default()
        };
        let job = s.submit_with_limits("test".into(), "", Some(Consent::Api(g)), false, limits);
        let (reply, _) = exchange(&listener, g, job, 200, &body, Some((&first, tail)));
        assert!(s.receive(reply).is_none() && s.review().is_none());
        let last = s.history.last().unwrap();
        if let Some(msg) = expected {
            assert!(
                last.role == Role::Notice && last.text.contains(msg),
                "{}",
                last.text
            );
        } else {
            assert!(last.role == Role::Assistant && last.text == "hi 🦀");
        }
    }
}

#[test]
fn encoded_wrapper_counts_toward_the_cap_before_posting() {
    let tmp = tempfile::tempdir().unwrap();
    let (listener, g) = fixture(Protocol::Anthropic);
    let mut s = Session::new(tmp.path().canonicalize().unwrap());
    s.model = g.model(MODEL).unwrap();
    let limits = Limits {
        max_input_bytes: 1500,
        ..Default::default()
    };
    s.preview_with_limits("test", false, limits, None).unwrap();
    let job = s.submit_with_limits("test".into(), "", Some(Consent::Api(g)), false, limits);
    let error = job.run(&AtomicBool::new(false)).err().unwrap();
    assert!(error.contains("API request exceeds"));
    assert!(listener.accept().is_err());
}

#[test]
fn full_access_preserves_turn_consent_and_native_replay_without_reviewer_calls() {
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(protocol);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        s.policy = Policy::FullAccess;
        let stop = AtomicBool::new(false);
        assert!(
            s.submit("no consent".into(), None)
                .run_with(&stop, |_, _| panic!("sent"))
                .is_err()
        );
        let job = s.submit("task".into(), Some(Consent::Api(g)));
        let (reply, request) = send(
            &listener,
            g,
            job,
            200,
            &call(protocol, "call-1").to_string(),
        );
        assert!(request.to_string().contains("Full access"));
        assert!(!request.to_string().contains("full_access_call"));
        let run = s.receive(reply).unwrap();
        assert!(run.running_shell() && s.review().is_none());
        let follow = s.receive(run.run(&stop)).unwrap();
        let (reply, request) = send(
            &listener,
            g,
            follow,
            200,
            &answer(protocol, "done").to_string(),
        );
        assert!(replay_output(protocol, &request, false).contains("result-from-working-directory"));
        assert!(s.receive(reply).is_none());
        assert_eq!(s.meter.details.review_calls, 0);
        assert!(
            s.submit("new turn".into(), None)
                .run_with(&stop, |_, _| panic!("reused"))
                .is_err()
        );
    }
}

#[test]
fn plan_replays_unsupported_requests_as_read_only_feedback() {
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(protocol);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        s.policy = Policy::Plan;
        let job = s.submit("plan".into(), Some(Consent::Api(g)));
        let (reply, _) = send(
            &listener,
            g,
            job,
            200,
            &call(protocol, "call-1").to_string(),
        );
        let follow = s.receive(reply).unwrap();
        assert!(!follow.running_shell() && s.review().is_none());
        let (reply, mut request) = send(
            &listener,
            g,
            follow,
            200,
            &answer(protocol, "plan ready").to_string(),
        );
        // Plan always opens with the project snapshot, ahead of the replayed exchange.
        let list = match protocol {
            Protocol::Anthropic => "messages",
            Protocol::OpenAI => "input",
            Protocol::Gemini => "contents",
        };
        let opening = request[list].as_array_mut().unwrap().remove(0);
        assert!(opening.to_string().contains("[Molt project snapshot]"));
        assert!(replay_output(protocol, &request, false).contains("Not run. Plan is read-only"));
        assert!(s.receive(reply).is_none());
        assert_eq!(s.meter.calls, 2);
    }
}

#[test]
fn responses_refusal_cannot_be_overridden_by_a_completed_tool_call() {
    let p = Protocol::OpenAI;
    let tmp = tempfile::tempdir().unwrap();
    let (listener, gateway) = fixture(p);
    let mut response = call(p, "refused");
    response["refusal"] = json!({"message":"private refusal"});
    let refusal = json!({"type":"refusal","refusal":"private refusal"});
    let (_, tail) = streamed(p, true);
    let mut accepted = vec![];
    for (name, body, streaming) in [
        ("terminal", response.to_string(), false),
        (
            "completed",
            event(json!({"type":"response.completed", "response": response})),
            true,
        ),
        (
            "part",
            event(json!({"type":"response.content_part.done","part":refusal})) + &tail,
            true,
        ),
        (
            "item",
            event(
                json!({"type":"response.output_item.done","item":{"type":"message","phase":"commentary","content":[refusal]}}),
            ) + &tail,
            true,
        ),
    ] {
        let mut session = Session::new(tmp.path().canonicalize().unwrap());
        session.model = gateway.model(MODEL).unwrap();
        session.policy = Policy::FullAccess;
        let job = session.submit("offline".into(), Some(Consent::Api(gateway)));
        let (reply, _) = exchange(
            &listener,
            gateway,
            job,
            200,
            &body,
            streaming.then_some(("", Tail::Complete)),
        );
        if reply.is_ok() {
            accepted.push(name);
            continue;
        }
        assert!(session.receive(reply).is_none());
        assert!(session.review().is_none() && session.approve(1).is_none());
        assert!(
            !session
                .history
                .last()
                .unwrap()
                .text
                .contains("private refusal")
        );
    }
    assert!(accepted.is_empty(), "accepted refused frames: {accepted:?}");
}

#[test]
fn a_refused_script_goes_back_under_its_own_call_with_the_reason() {
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let (listener, g) = fixture(protocol);
        let mut s = Session::new(tmp.path().canonicalize().unwrap());
        s.model = g.model(MODEL).unwrap();
        s.policy = Policy::FullAccess;
        let script = format!("echo no > marker # {}", "x".repeat(8192));
        let body = call(protocol, "call-1")
            .to_string()
            .replace(COMMAND, &script);
        let job = s.submit("task".into(), Some(Consent::Api(g)));
        let (reply, _) = send(&listener, g, job, 200, &body);
        let follow = s.receive(reply).unwrap();
        assert!(!follow.running_shell());
        let (reply, request) = send(
            &listener,
            g,
            follow,
            200,
            &call(protocol, "call-2").to_string(),
        );
        // The provider gets its own call back in full, with the reason as the result.
        let sent = request.to_string();
        assert!(sent.contains(&script) && sent.matches("call-1").count() >= 2);
        assert!(sent.contains("bytes and the limit is 8192."));
        assert!(!sent.contains("more bytes not shown"));
        // The corrected call runs as usual, and only that one.
        let run = s.receive(reply).unwrap();
        assert!(run.running_shell());
        assert_eq!(s.history.last().unwrap().text, COMMAND);
        s.receive(run.run(&AtomicBool::new(false))).unwrap();
        assert!(!tmp.path().join("marker").exists());
        let saved = serde_json::to_string(&s).unwrap();
        assert!(saved.contains("more bytes not shown") && !saved.contains("call-1"));
    }
}

/// Every API format gets the project snapshot and AGENTS.md as one first user message,
/// ahead of the conversation and the same in each call, never as a system instruction.
#[test]
fn project_instructions_open_the_conversation_as_ordinary_user_text() {
    const RULE: &str = "Run `make check` before you finish.";
    for protocol in Protocol::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().canonicalize().unwrap();
        std::fs::write(cwd.join("AGENTS.md"), RULE).unwrap();
        let (listener, g) = fixture(protocol);
        let mut s = Session::new(cwd);
        s.model = g.model(MODEL).unwrap();
        let job = s.submit_with_reads("task".into(), Some(Consent::Api(g)), true);
        let first = call(protocol, "call-1").to_string();
        let (reply, one) = send(&listener, g, job, 200, &first);
        assert!(s.receive(reply).is_none());
        let run = s.approve(1).unwrap();
        let follow = s.receive(run.run(&AtomicBool::new(false))).unwrap();
        let done = answer(protocol, "done").to_string();
        let (reply, two) = send(&listener, g, follow, 200, &done);
        assert!(s.receive(reply).is_none());
        let list = match protocol {
            Protocol::Anthropic => "messages",
            Protocol::OpenAI => "input",
            Protocol::Gemini => "contents",
        };
        for request in [&one, &two] {
            assert_eq!(request.to_string().matches("make check").count(), 1);
            let opening = &request[list][0];
            assert_eq!(opening["role"], "user");
            let text = opening.to_string();
            assert!(text.contains("[Molt project instructions]") && text.contains("make check"));
            // Once the file begins, every line is its authors', so the snapshot leads.
            assert!(
                text.find("[Molt project snapshot]") < text.find("[Molt project instructions]")
            );
            assert!(request[list][1].to_string().contains("task"));
        }
        assert_eq!(one[list][0], two[list][0]);

        // Without the file the snapshot opens alone, and stays as it was taken.
        std::fs::rename(s.cwd().join("AGENTS.md"), s.cwd().join("other.md")).unwrap();
        let job = s.submit_with_reads("next".into(), Some(Consent::Api(g)), true);
        let (reply, request) = send(&listener, g, job, 200, &done);
        assert!(s.receive(reply).is_none());
        let opening = request[list][0].to_string();
        assert!(opening.contains("[Molt project snapshot]") && opening.contains("AGENTS.md\""));
        assert!(!opening.contains("[Molt project instructions]") && !opening.contains("other.md"));

        // Without sharing, the request is what it was before Molt knew the file.
        let job = s.submit("next".into(), Some(Consent::Api(g)));
        let (_, request) = send(&listener, g, job, 200, &done);
        assert!(!request.to_string().contains("[Molt project"));
    }
}
/// Signed thinking is valid only after the same messages, and this is the first one.
#[test]
fn an_edited_agents_file_drops_the_thinking_signed_before_it() {
    let p = Protocol::Anthropic;
    for edited in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().canonicalize().unwrap();
        let file = cwd.join("AGENTS.md");
        std::fs::write(&file, "first version").unwrap();
        let (listener, g) = fixture(p);
        let mut s = Session::new(cwd);
        s.model = g.model(MODEL).unwrap();
        let mut frame = call(p, "call-1");
        let think = json!({"type":"thinking","thinking":"","signature":"signed"});
        frame["content"].as_array_mut().unwrap().insert(0, think);
        let job = s.submit_with_reads("task".into(), Some(Consent::Api(g)), true);
        let (reply, _) = send(&listener, g, job, 200, &frame.to_string());
        assert!(s.receive(reply).is_none());
        let run = s.approve(1).unwrap();
        let follow = s.receive(run.run(&AtomicBool::new(false))).unwrap();
        // A new file changes nothing in the first message: the snapshot is fixed.
        std::fs::write(file.with_file_name("new.rs"), "").unwrap();
        if edited {
            std::fs::write(&file, "second version").unwrap();
        }
        let done = answer(p, "done").to_string();
        let (_, request) = send(&listener, g, follow, 200, &done);
        let text = request.to_string();
        assert_eq!(text.contains("signed"), !edited);
        assert_eq!(text.contains("second version"), edited);
        // The call and its result return either way.
        assert!(text.contains("call-1") && text.contains("tool_result"));
    }
}
