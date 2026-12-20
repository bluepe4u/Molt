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
}
impl vault::Vault for Memory {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        Ok(self.items.borrow().get(name).cloned().map(Zeroizing::new))
    }
    fn put(&self, name: &str, data: &[u8]) -> Result<(), String> {
        if name == "current" && self.fail.get() {
            return Err("failed".into());
        }
        self.items.borrow_mut().insert(name.into(), data.to_vec());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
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
    let mut account = vault::load(&store).unwrap().unwrap();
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
        vault::load(&store)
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
