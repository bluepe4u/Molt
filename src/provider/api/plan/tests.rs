use super::*;
use crate::agent::{Reply, Session};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

#[derive(Default)]
struct Memory {
    items: RefCell<HashMap<String, Vec<u8>>>,
    fail: Cell<bool>,
    single: bool,
    reads: Cell<usize>,
    cache: std::sync::Mutex<Option<vault::Cached>>,
    revision: Cell<Option<uuid::Uuid>>,
    deny_revision: Cell<bool>,
    deny_delete: Cell<bool>,
}
impl vault::Vault for Memory {
    fn single_item_cache(&self) -> Option<&std::sync::Mutex<Option<vault::Cached>>> {
        self.single.then_some(&self.cache)
    }
    fn revision(&self) -> Result<Option<uuid::Uuid>, String> {
        if self.deny_revision.get() {
            return Err("denied".into());
        }
        Ok(self.revision.get())
    }
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        self.reads.set(self.reads.get() + 1);
        Ok(self.items.borrow().get(name).cloned().map(Zeroizing::new))
    }
    fn put(&self, name: &str, data: &[u8]) -> Result<(), String> {
        if name == "current" && self.fail.get() {
            return Err("failed".into());
        }
        if name == "current" {
            self.revision.set(Some(uuid::Uuid::new_v4()));
        }
        self.items.borrow_mut().insert(name.into(), data.to_vec());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        if self.deny_delete.get() {
            return Err("denied".into());
        }
        self.items.borrow_mut().remove(name);
        Ok(())
    }
}
fn fixture(suffix: &str) -> Exchange {
    Exchange {
        access_token: format!("{}-{suffix}", "fixture".repeat(790)),
        refresh_token: format!("fixture-refresh-{suffix}"),
        scope: PLAN.into(),
        token_type: "Bearer".into(),
        id_token: None,
        expires_in: 3600,
    }
}
fn connected(suffix: &str) -> Account {
    Account {
        host: uuid::Uuid::new_v4(),
        registration: Some(Registration {
            client_id: "oaiapp_fixture".into(),
            subject: "fixture".into(),
            tokens: Some(fixture(suffix).tokens().unwrap()),
        }),
    }
}

#[test]
fn mac_upgrade_reads_each_legacy_secret_once_and_reuses_only_the_bearer() {
    let mut store = Memory::default();
    let a = connected("existing");
    vault::save(&store, &a).unwrap();
    let old_items = store.items.borrow().len();
    assert!(old_items > 3);
    store.single = true;
    store.reads.set(0);
    let stop = AtomicBool::new(false);
    let access = || access_locked(&store, &stop, |_| panic!("unexpected renewal")).unwrap();
    for _ in 0..100 {
        assert!(access().ends_with("-existing"));
    }
    assert_eq!(store.reads.get(), old_items);
    assert_eq!(store.items.borrow().len(), 1);
    // A restarted client makes one secret read, then none per model or turn.
    store.cache.lock().unwrap().take();
    for _ in 0..10 {
        assert!(access().ends_with("-existing"));
    }
    assert_eq!(store.reads.get(), old_items + 1);
    let loaded = vault::load(&store, &stop).unwrap().unwrap();
    assert_eq!(loaded.host, a.host);
    assert_eq!(
        loaded.registration.unwrap().tokens.unwrap().refresh,
        "fixture-refresh-existing"
    );
}

#[test]
fn mac_upgrade_never_overwrites_a_broken_account_or_discards_a_denied_write() {
    let mut store = Memory::default();
    vault::save(&store, &connected("existing")).unwrap();
    store.single = true;
    let stop = AtomicBool::new(false);
    let before = store.items.borrow().clone();
    store.fail.set(true);
    assert!(vault::load(&store, &stop).is_err());
    assert!(*store.items.borrow() == before);
    store.fail.set(false);
    let part = before.keys().find(|k| k.ends_with("-1")).unwrap();
    store.items.borrow_mut().remove(part);
    let broken = store.items.borrow().clone();
    assert!(vault::load(&store, &stop).is_err());
    assert!(*store.items.borrow() == broken);
    assert!(vault::cached(&store).unwrap().is_none());
}

#[test]
fn mac_interrupted_cleanup_resumes_without_rereading_old_secrets() {
    let mut store = Memory::default();
    vault::save(&store, &connected("old")).unwrap();
    let stop = AtomicBool::new(false);
    store.single = true;
    store.deny_delete.set(true);
    assert!(vault::load(&store, &stop).is_err());
    assert!(store.items.borrow().len() > 1);
    store.deny_delete.set(false);
    store.reads.set(0);
    assert!(
        access_locked(&store, &stop, |_| panic!())
            .unwrap()
            .ends_with("-old")
    );
    assert_eq!(store.items.borrow().len(), 1);
    assert_eq!(store.reads.get(), 1);
}

#[test]
fn mac_other_process_rotation_sign_out_and_denied_metadata_invalidate_access() {
    let store = Memory {
        single: true,
        ..Default::default()
    };
    let stop = AtomicBool::new(false);
    let access = || access_locked(&store, &stop, |_| panic!("unexpected renewal"));
    let mut a = connected("old");
    vault::save(&store, &a).unwrap();
    vault::remember(&store, &a); // Settings check or sign-in
    assert!(access().unwrap().ends_with("-old"));
    assert_eq!(store.reads.get(), 0);
    store.deny_revision.set(true);
    assert!(access().is_err());
    assert!(store.cache.lock().unwrap().is_none());
    store.deny_revision.set(false);
    assert!(access().unwrap().ends_with("-old"));
    // Keep this process's cache alive while a second client replaces the item.
    let other_write = |a: &Account| {
        let cached = store.cache.lock().unwrap().take();
        vault::save(&store, a).unwrap();
        *store.cache.lock().unwrap() = cached;
    };
    a.registration.as_mut().unwrap().tokens = Some(fixture("new").tokens().unwrap());
    other_write(&a);
    assert!(access().unwrap().ends_with("-new"));
    a.registration.as_mut().unwrap().tokens = None;
    other_write(&a);
    assert!(access().is_err_and(|e| e == SIGN_IN));
    assert!(vault::cached(&store).unwrap().is_none());
}

#[test]
fn mac_expiry_renews_once_and_local_sign_out_clears_access() {
    let store = Memory {
        single: true,
        ..Default::default()
    };
    let stop = AtomicBool::new(false);
    let mut a = connected("old");
    a.registration
        .as_mut()
        .unwrap()
        .tokens
        .as_mut()
        .unwrap()
        .expires = crate::now() + REFRESH_MARGIN;
    vault::save(&store, &a).unwrap();
    vault::remember(&store, &a);
    assert!(vault::cached(&store).unwrap().is_none());
    assert!(
        access_locked(&store, &stop, |_| Ok(fixture("fresh")))
            .unwrap()
            .ends_with("-fresh")
    );
    assert!(
        access_locked(&store, &stop, |_| panic!())
            .unwrap()
            .ends_with("-fresh")
    );
    assert_eq!(store.reads.get(), 1);
    assert_eq!(store.items.borrow().len(), 1);
    a.registration.as_mut().unwrap().tokens = None;
    vault::save(&store, &a).unwrap();
    assert!(vault::cached(&store).unwrap().is_none());
    assert!(access_locked(&store, &stop, |_| panic!()).is_err_and(|e| e == SIGN_IN));
}

#[test]
fn rotation_is_atomic_and_cancellation_never_discards_the_new_refresh_token() {
    let store = Memory::default();
    let stop = AtomicBool::new(false);
    let mut old = fixture("old").tokens().unwrap();
    old.expires = 1;
    let a = Account {
        host: uuid::Uuid::new_v4(),
        registration: Some(Registration {
            client_id: "oaiapp_fixture".into(),
            subject: "fixture".into(),
            tokens: Some(old),
        }),
    };
    vault::save(&store, &a).unwrap();
    let before = store.items.borrow().clone();
    assert!(before.len() > 3);
    store.fail.set(true);
    assert!(vault::save(&store, &a).is_err());
    assert_eq!(*store.items.borrow(), before);
    store.fail.set(false);
    assert!(access_locked(&store, &stop, |_| Err(FAILED)).is_err());
    assert_eq!(*store.items.borrow(), before);
    assert!(
        access_locked(&store, &stop, |form| {
            assert!(form.contains(&("refresh_token", "fixture-refresh-old")));
            assert!(form.contains(&("resource", RESOURCE)));
            stop.store(true, Ordering::Relaxed);
            Ok(fixture("new"))
        })
        .is_err()
    );
    stop.store(false, Ordering::Relaxed);
    let token = access_locked(&store, &stop, |_| panic!("unnecessary refresh")).unwrap();
    assert!(token.ends_with("-new"));
    let mut account = vault::load(&store, &stop).unwrap().unwrap();
    let t = account
        .registration
        .as_mut()
        .unwrap()
        .tokens
        .as_mut()
        .unwrap();
    assert_eq!(t.refresh, "fixture-refresh-new");
    t.expires = 0;
    vault::save(&store, &account).unwrap();
    assert!(access_locked(&store, &stop, |_| Err(SIGN_IN)).is_err());
    assert!(
        vault::load(&store, &stop)
            .unwrap()
            .unwrap()
            .registration
            .unwrap()
            .tokens
            .is_none()
    );
}
#[test]
fn credentials_never_become_model_data_or_api_grants() {
    let mut bad = fixture("bad");
    bad.scope = "chatgpt.tokens.use.direct.extra".into();
    assert!(bad.tokens().is_err());
    let t = fixture("plan").tokens().unwrap();
    let req = request(b"{}".to_vec(), &t.access).unwrap().build().unwrap();
    assert_eq!(req.url().as_str(), "https://api.openai.com/v1/responses");
    assert!(req.headers()["authorization"].is_sensitive());
    assert!(!format!("{req:?}").contains(&t.access));
    assert!(!Model::default().authorized(Some(Consent::Direct(Protocol::OpenAI))));
    let list = json!({"models":[{"slug":"hidden","display_name":"hidden","visibility":"hide"},{"slug":"new","display_name":"New","visibility":"list"}]});
    assert_eq!(
        catalog(list.to_string().as_bytes(), &t.access).unwrap(),
        [("new".into(), "New".into())]
    );
    assert!(catalog(list.to_string().as_bytes(), "New").is_err());
}
fn comment() -> Value {
    json!({"type":"message","phase":"commentary","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Checking."}]})
}
fn tool() -> Value {
    json!({"type":"function_call","name":"shell","namespace":"molt","call_id":"call_fixture","arguments":r#"{"command":"echo fixture","timeout_s":3}"#,"status":"completed"})
}
fn completed(output: Value) -> Value {
    json!({"status":"completed","id":"resp_test","output":output,"usage":{"input_tokens":8,"output_tokens":2}})
}
#[test]
fn plan_stream_to_manual_denial_replays_only_the_correlated_call() {
    let model = Model::default().with_id("gpt-6.3-astra");
    let mut s = Session::new(std::env::temp_dir());
    s.model = model.clone();
    let stop = AtomicBool::new(false);
    let job = s.submit("fixture".into(), None);
    let reply = job.run_with(&stop, |req, _| {
        let data: Value =
            serde_json::from_slice(&encode(Protocol::OpenAI, &model, &req, false)?.0).unwrap();
        assert_eq!(data["store"], false);
        assert_eq!(data["stream"], true);
        assert_eq!(data["parallel_tool_calls"], false);
        assert_eq!(data["tools"].as_array().unwrap().len(), 1);
        let ns = &data["tools"][0];
        assert_eq!(ns["type"], "namespace");
        assert_eq!(ns["name"], "molt");
        assert_eq!(ns["tools"].as_array().unwrap().len(), 1);
        assert_eq!(ns["tools"][0]["name"], "shell");
        let (tx, rx) = std::sync::mpsc::channel();
        let mut stream = sse::Stream::new(
            Protocol::OpenAI,
            Arc::new(move |d| match d {
                Delta::Progress(t) => tx.send(t.to_owned()).unwrap(),
                _ => panic!("not answer text"),
            }),
            None,
        );
        for event in [
            json!({"type":"response.output_item.added","item":comment()}),
            json!({"type":"response.output_text.delta","delta":"Checking."}),
            json!({"type":"response.output_item.done","item":comment()}),
            json!({"type":"response.output_item.done","item":tool()}),
            json!({"type":"response.completed","response":completed(json!([comment(),tool()]))}),
        ] {
            stream.push(format!("data: {event}\n\n").as_bytes())?;
        }
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["Checking."]);
        decode(Protocol::OpenAI, &model, &stream.finish()?)
    });
    assert!(s.receive(reply).is_none());
    assert_eq!(s.review().unwrap().command, "echo fixture");
    let job = s.deny_with(1, "no").unwrap();
    assert!(s.approve(1).is_none());
    job.run_with(&stop, |req, _| {
        let data: Value =
            serde_json::from_slice(&encode(Protocol::OpenAI, &model, &req, false)?.0).unwrap();
        assert_eq!(data["input"][1]["namespace"], "molt");
        assert_eq!(data["input"][1]["call_id"], "call_fixture");
        assert_eq!(data["input"][2]["type"], "function_call_output");
        assert_eq!(data["input"][2]["call_id"], "call_fixture");
        assert!(!data.to_string().contains("Checking."));
        Completion::answer("ok".into())
    })
    .unwrap();
    assert!(!serde_json::to_string(&s).unwrap().contains("call_fixture"));
}
#[test]
fn missing_unknown_or_duplicate_native_calls_do_not_run() {
    let model = Model::default();
    let mut invalid = tool();
    invalid["namespace"] = "functions".into();
    let mut bad = tool();
    bad["arguments"] = r#"{"command":"a","command":"b","timeout_s":2}"#.into();
    for output in [
        json!([invalid]),
        json!([bad]),
        json!([tool(), tool()]),
        json!([comment()]),
        json!([tool(), comment()]),
    ] {
        assert!(decode(Protocol::OpenAI, &model, &completed(output).to_string()).is_err());
    }
    let mut s = Session::new(std::env::temp_dir());
    s.policy = Policy::ChatOnly;
    let job = s.submit("fixture".into(), None);
    let reply = job.run_with(&AtomicBool::new(false), |req, _| {
        let data: Value =
            serde_json::from_slice(&encode(Protocol::OpenAI, &model, &req, false)?.0).unwrap();
        assert!(data.get("tools").is_none());
        Completion::answer(r#"{"molt":"shell","command":"pwd","timeout_s":5}"#.into())
    });
    assert!(matches!(reply, Ok(Reply::Model(_))));
    assert!(s.receive(reply).is_none() && s.review().is_none());
}

// Exercise the real request headers and streaming decoder on a disposable
// listener. No token, credential store, project or external network.
fn stream_reply(content_type: Option<&str>, body: String) -> Result<String, String> {
    use std::{
        io::{Read, Write},
        net::{Ipv4Addr, TcpListener},
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let header = content_type.map_or(String::new(), |s| format!("Content-Type: {s}\r\n"));
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut buf = [0; 1024];
        while !request.ends_with(b"\r\n\r\n") {
            let n = socket.read(&mut buf).unwrap();
            assert!(n > 0 && request.len() < 4096);
            request.extend_from_slice(&buf[..n]);
        }
        let wire = String::from_utf8(request).unwrap().to_ascii_lowercase();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\n{header}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        wire
    });
    let request = transport::client_builder()
        .https_only(false)
        .build()
        .unwrap()
        .post(format!("http://{addr}/v1/responses"));
    let result = transport::execute(
        request,
        transport::Route::ChatGPT,
        &AtomicBool::new(false),
        Some(Arc::new(|_| {})),
        None,
        Limits::legacy(),
    );
    let wire = server.join().unwrap();
    assert!(wire.contains("\r\naccept: text/event-stream\r\n"));
    assert!(!wire.contains("authorization:"));
    result
}

#[test]
fn plan_uses_completed_events_even_if_the_content_type_is_wrong_or_missing() {
    let answer = json!({"type":"message","role":"assistant","phase":"final_answer","status":"completed","content":[{"type":"output_text","text":"READY"}]});
    for mime in [
        None,
        Some("text/plain; charset=utf-8"),
        Some("application/json"),
        Some("application/octet-stream"),
        Some("text/event-stream"),
    ] {
        let terminal = json!({"type":"response.completed","response":completed(json!([answer]))});
        let frame = stream_reply(mime, format!("data: {{\"type\":\"keepalive\"}}\n\nevent: response.completed\ndata: {terminal}\n\n")).unwrap();
        assert_eq!(
            decode(Protocol::OpenAI, &Model::default(), &frame)
                .unwrap()
                .result,
            "READY"
        );
    }
}

#[test]
fn plan_never_promotes_json_or_incomplete_streams_and_redacts_diagnostics() {
    let call = completed(json!([tool()]));
    for body in [
        call.to_string(),
        format!(
            "data: {{\"type\":\"response.output_item.done\",\"item\":{}}}\n\n",
            tool()
        ),
        "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"private\"}}}\n\n"
            .into(),
        "<html>private</html>".into(),
        String::new(),
    ] {
        let error = stream_reply(Some("private/secret"), body).unwrap_err();
        assert!(error.contains("HTTP 200"));
        assert!(
            !error.contains("private")
                && !error.contains("secret")
                && !error.contains("echo fixture")
        );
    }
}

#[test]
fn plan_transport_exposes_only_classified_stream_errors_and_validated_calls() {
    let terminal = json!({"type":"response.completed","response":completed(json!([tool()]))});
    let frame = stream_reply(Some("application/json"), format!("data: {terminal}\n\n")).unwrap();
    let c = decode(Protocol::OpenAI, &Model::default(), &frame).unwrap();
    assert!(matches!(c.intent, Intent::Shell { .. }));
    let failed = json!({"type":"response.failed", "response":{"error":{"code":"subscription_sharing_usage_limit_exceeded","message":"private"}}});
    let err = stream_reply(None, format!("data: {failed}\n\n")).unwrap_err();
    assert!(err.contains("usage limits") && !err.contains("private"));
}

#[test]
fn plan_http_tool_review_and_follow_up_keep_the_original_call_id() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(dir.path().canonicalize().unwrap());
    let stop = AtomicBool::new(false);
    let job = session.submit("offline test".into(), None);
    let infer = |job: crate::agent::Job, item: Value, follow_up: bool| {
        job.run_with(&stop, |req, _| {
            let wire: Value =
                serde_json::from_slice(&encode(Protocol::OpenAI, req.model, &req, true)?.0)
                    .unwrap();
            assert_eq!(wire["stream"], true);
            assert_eq!(wire["store"], false);
            if follow_up {
                let output = &wire["input"][2];
                assert_eq!(output["type"], "function_call_output");
                assert_eq!(output["call_id"], "call_fixture");
                assert!(output["output"].as_str().unwrap().contains("fixture"));
            }
            let event = json!({"type":"response.completed","response":completed(json!([item]))});
            let frame = stream_reply(Some("text/plain"), format!("data: {event}\n\n"))?;
            decode(Protocol::OpenAI, req.model, &frame)
        })
    };
    assert!(session.receive(infer(job, tool(), false)).is_none());
    assert_eq!(session.review().unwrap().command, "echo fixture");
    let shell = session.approve(1).unwrap();
    assert!(session.approve(1).is_none());
    let follow = session.receive(shell.run(&stop)).unwrap();
    let answer = json!({"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Done"}]});
    assert!(session.receive(infer(follow, answer, true)).is_none());
    assert_eq!(session.history.last().unwrap().text, "Done");
    assert!(session.review().is_none());
}

fn events(frames: &[Value]) -> String {
    frames.iter().map(|v| format!("data: {v}\n\n")).collect()
}

#[test]
fn plan_compact_completion_uses_only_done_items_not_the_preview() {
    let message = json!({"type":"message","role":"assistant","id":"msg_1","phase":"final_answer","content":[{"type":"output_text","text":"READY-29"}]});
    let done = json!({"type":"response.output_item.done","output_index":0,"item":message,"sequence_number":4});
    let complete = json!({"type":"response.completed","response":{"id":"resp1","status":"completed","output":[],"usage":{"input_tokens":6,"output_tokens":3}},"sequence_number":5});
    let mut body = events(&[
        json!({"type":"response.created","response":{"id":"resp1"},"sequence_number":0}),
        json!({"type":"response.output_item.added","output_index":0,"item":{"id":"msg_1","type":"message"},"sequence_number":1}),
        json!({"type":"response.output_text.delta","delta":"preview only","sequence_number":2}),
        json!({"type":"response.output_text.done","sequence_number":3}),
        done.clone(),
        complete.clone(),
    ]);
    let frame = stream_reply(None, body.clone()).unwrap();
    let answer = decode(Protocol::OpenAI, &Model::default(), &frame).unwrap();
    assert_eq!(answer.result, "READY-29");
    assert_eq!(answer.usage.output_tokens, 3);
    body.push_str(&events(&[
        json!({"type":"response.metadata","sequence_number":0}),
        json!({"type":"keepalive"}),
    ]));
    body.push_str("data: [DONE]\n\n");
    assert!(stream_reply(None, body).is_ok());
    let minimal = json!({"type":"response.completed","response":{"id":"resp1"}});
    let frame = stream_reply(None, events(&[done.clone(), minimal])).unwrap();
    let answer = decode(Protocol::OpenAI, &Model::default(), &frame).unwrap();
    assert_eq!(answer.result, "READY-29");
    assert!(answer.equivalent(&Model::default()).is_none());
    let mut missing = complete.clone();
    missing["response"]
        .as_object_mut()
        .unwrap()
        .remove("output");
    let frame = stream_reply(None, events(&[done.clone(), missing])).unwrap();
    assert_eq!(
        decode(Protocol::OpenAI, &Model::default(), &frame)
            .unwrap()
            .result,
        "READY-29"
    );
    for frames in [
        vec![done.clone()],
        vec![complete.clone()],
        vec![done.clone(), complete.clone(), complete.clone()],
        vec![
            done.clone(),
            complete.clone(),
            json!({"type":"response.failed"}),
        ],
        vec![
            json!({"type":"response.output_text.delta","delta":"READY-29"}),
            complete,
        ],
    ] {
        assert!(stream_reply(None, events(&frames)).is_err());
    }
}

#[test]
fn compact_tool_results_require_complete_unambiguous_correlated_items() {
    let mut call = tool();
    call["id"] = "item1".into();
    let added = json!({"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","id":"item1"}});
    let done = json!({"type":"response.output_item.done","output_index":0,"item":call});
    let terminal = json!({"type":"response.completed","response":completed(json!([]))});
    let run = |frames: &[Value]| {
        let wire = stream_reply(None, events(frames))?;
        decode(Protocol::OpenAI, &Model::default(), &wire)
    };
    let result = run(&[added.clone(), done.clone(), terminal.clone()]).unwrap();
    assert!(matches!(result.intent, Intent::Shell { timeout_s: 3, .. }));
    let mut refused = terminal.clone();
    refused["response"]["refusal"] = json!({"reason":"private refusal"});
    assert!(run(&[done.clone(), refused]).is_err());
    let part = json!({"type":"response.content_part.added","part":{"type":"refusal","refusal":"private refusal"}});
    assert!(run(&[part, done.clone(), terminal.clone()]).is_err());
    let mut wrong = done.clone();
    wrong["item"]["id"] = "other".into();
    let mut gap = done.clone();
    gap["output_index"] = 1.into();
    let mut other = terminal.clone();
    other["response"]["output"] = json!([call]);
    other["response"]["output"][0]["call_id"] = "wrong".into();
    let mut cut = terminal.clone();
    cut["response"]["status"] = "incomplete".into();
    for frames in [
        vec![done.clone(), cut],
        vec![added.clone(), wrong, terminal.clone()],
        vec![gap, terminal.clone()],
        vec![done.clone(), done.clone(), terminal.clone()],
        vec![added, terminal.clone()],
        vec![done.clone(), other],
        vec![done, terminal, json!({"type":"response.incomplete"})],
    ] {
        assert!(run(&frames).is_err());
    }
    let bad = events(&[
        json!({"type":"response.output_text.delta","delta":"READY"}),
        json!({"type":"private-event-name","message":"private-data"}),
    ]);
    let error = stream_reply(None, bad).unwrap_err();
    assert!(error.contains("event 2: unsupported event type") && !error.contains("private"));
}

#[test]
fn restart_chat_only_chatgpt_body_contains_the_same_exchange_in_parent_and_fork() {
    for mut s in crate::provider::tests::restart_chats(Provider::OpenAI) {
        let job = s.submit("first marker?".into(), None);
        job.run_with(&AtomicBool::new(false), |req, _| {
            let (body, _) = encode(Protocol::OpenAI, req.model, &req, true)?;
            let wire:Value = serde_json::from_slice(&body).unwrap();
            assert!(wire.get("tools").is_none());
            let input = wire["input"].as_array().unwrap();
            assert_eq!(input.len(), 7);
            assert_eq!(&input[..6], json!([
                {"role":"user","content":"offline task"}, {"role":"assistant","content":"FIRST-42"},
                {"role":"user","content":"stopped travelogue"}, {"role":"user","content":"resume"},
                {"role":"assistant","content":"RESUMED-54"}, {"role":"user","content":"first marker?"}
            ]).as_array().unwrap());
            assert!(req.input.memory.is_none() && req.input.cwd.is_empty() && !req.input.native_reads);
            Completion::answer("FIRST-42".into())
        }).unwrap();
    }
}

#[test]
fn stalled_os_dialog_does_not_prevent_cancellation_or_allow_a_late_dispatch() {
    use std::sync::mpsc;
    for cancel in [true, false] {
        let stop = Arc::new(AtomicBool::new(false));
        let trigger = stop.clone();
        let (release, wait) = mpsc::channel();
        let (observed, done) = mpsc::channel();
        let result = credential_wait(
            &stop,
            if cancel {
                Duration::from_secs(3)
            } else {
                Duration::from_millis(60)
            },
            move |worker_stop| {
                if cancel {
                    trigger.store(true, Ordering::Relaxed);
                }
                wait.recv_timeout(Duration::from_secs(4)).unwrap();
                observed.send(worker_stop.load(Ordering::Relaxed)).unwrap();
                Ok(Zeroizing::new("late fixture".into()))
            },
        );
        release.send(()).unwrap();
        assert!(done.recv_timeout(Duration::from_secs(2)).unwrap());
        assert!(result.is_err_and(|e| if cancel {
            e == "Stopped"
        } else {
            e.contains("No prompt sent")
        }));
    }
    let stop = AtomicBool::new(false);
    assert!(
        credential_wait(&stop, Duration::from_secs(2), |_| Ok(Zeroizing::new(
            String::from("fixture")
        )))
        .is_ok()
    );
    stop.store(true, Ordering::Relaxed);
    assert!(credential_wait(&stop, Duration::from_secs(1), |_| panic!("pre-cancelled")).is_err());
}

#[test]
fn expired_plan_budget_cannot_reach_the_listener() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let req = transport::client_builder()
        .https_only(false)
        .build()
        .unwrap()
        .post(format!("http://{}", listener.local_addr().unwrap()));
    let limits = Limits::default();
    let err = transport::execute_remaining(
        req,
        transport::Route::ChatGPT,
        &AtomicBool::new(false),
        None,
        None,
        limits,
        Duration::from_secs(limits.inference_total_s),
    )
    .unwrap_err();
    assert!(err.contains("total time limit"));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
