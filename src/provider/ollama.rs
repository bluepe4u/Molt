//! Direct model transport. No host CLI and no text-to-command interpretation.
use super::*;
use crate::agent::{Input, Policy, Request, Role};

#[derive(Debug)]
pub(crate) struct Replay {
    command: String,
    timeout_s: u64,
    id: Option<String>,
}

fn tool(max_s: u64) -> Value {
    json!({"type":"function","function":{
        "name":"shell","description":"Propose a script for the current shell and working directory.",
        "parameters":{"type":"object","additionalProperties":false,
            "properties":{"command":{"type":"string"},"timeout_s":{"type":"integer","minimum":1,"maximum":max_s}},
            "required":["command","timeout_s"]}
    }})
}

fn body(model: &Model, input: &Input) -> Value {
    let mut messages = vec![json!({"role":"system","content":RUNTIME})];
    if let Some(text) = &input.project_instructions {
        messages.push(json!({"role":"user","content":text}));
    }
    // Tool results are data. Never promote an editable role into a system message.
    let mut entries = input.history.iter().peekable();
    while let Some(item) = entries.next() {
        if let Some(NativeCall::Ollama(original)) = &item.native_call
            && item.role == Role::Command
            && let Some(output) = entries.next_if(|e| e.role == Role::Output)
        {
            let mut call = json!({"function":{"name":"shell","arguments":{"command":original.command,"timeout_s":original.timeout_s}}});
            let mut result = json!({"role":"tool","tool_name":"shell","content":output.text});
            if let Some(id) = &original.id {
                call["id"] = json!(id);
                result["tool_call_id"] = json!(id);
            }
            messages.push(json!({"role":"assistant","content":"","tool_calls":[call]}));
            messages.push(result);
            continue;
        }
        match item.role {
            Role::Assistant => messages.push(json!({"role":"assistant","content":item.text})),
            Role::User => messages.push(json!({"role":"user","content":item.text})),
            _ => messages.push(json!({"role":"user","content":json!(item).to_string()})),
        }
    }
    messages.push(json!({"role":"user","content":input.runtime()}));
    let mut data = json!({"model":model.id,"stream":false,"messages":messages});
    if input.mode != Policy::ChatOnly.label() {
        data["tools"] = json!([tool(input.command_timeout_max_s)]);
    }
    data
}

fn encode(request: &Request<'_>, streaming: bool) -> Result<Vec<u8>, String> {
    let mut data = if request.review.is_some() {
        let text = std::str::from_utf8(&request.encoded).map_err(|_| "Invalid review input")?;
        json!({"model":request.model.id,"messages":[{"role":"system","content":REVIEW},{"role":"user","content":text}]})
    } else {
        body(request.model, request.input)
    };
    data["stream"] = json!(streaming && request.review.is_none());
    let bytes = data.to_string().into_bytes();
    if bytes.len() > request.limits.max_input_bytes {
        return Err("Ollama request exceeds the context limit.".into());
    }
    Ok(bytes)
}

pub(super) fn ask(
    request: Request<'_>,
    stop: &AtomicBool,
    sink: Option<Sink>,
) -> Result<Completion, String> {
    let bytes = encode(&request, sink.is_some())?;
    let mut cmd = local_client()?;
    cmd.args([
        "--no-buffer",
        "--header",
        "Content-Type: application/json",
        "--data-binary",
        "@-",
        "http://127.0.0.1:11434/api/chat",
    ]);
    let out = CliInput {
        bytes,
        limits: request.limits,
    }
    .capture(cmd, stop, watch(Provider::Ollama, sink))
    .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "{} Use a tool-capable model or Chat only.\n{}",
            Provider::Ollama.instructions(),
            out.stderr
        ));
    }
    parse(&out.stdout)
}

#[derive(Deserialize)]
struct Frame {
    done: bool,
    done_reason: Option<String>,
    #[serde(deserialize_with = "object")]
    message: Message,
    error: Option<Value>,
    prompt_eval_count: Option<u64>,
    eval_count: Option<u64>,
}
#[derive(Deserialize)]
struct Message {
    role: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    tool_calls: Vec<Object<Call>>,
    function_call: Option<Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    #[serde(deserialize_with = "object")]
    function: Function,
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Function {
    name: String,
    #[serde(deserialize_with = "object")]
    arguments: Arguments,
    index: Option<u64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    command: String,
    timeout_s: u64,
}

pub(super) fn parse(text: &str) -> Result<Completion, String> {
    let invalid = "Expected a complete Ollama answer or a single shell request.";
    if text.contains('\u{fffd}') {
        return Err(invalid.into());
    }
    let mut content = String::new();
    let mut calls = Vec::new();
    let mut final_frame = None;
    for line in text.lines() {
        unique::parse(line).map_err(|_| invalid)?;
        let Object(mut frame): Object<Frame> = serde_json::from_str(line).map_err(|_| invalid)?;
        let msg = &mut frame.message;
        if final_frame.is_some()
            || frame.error.is_some()
            || msg.role != "assistant"
            || msg.function_call.is_some()
            || (frame.done && frame.done_reason.as_deref() != Some("stop"))
            || (!frame.done && frame.done_reason.is_some())
        {
            return Err(invalid.into());
        }
        content.push_str(&msg.content);
        calls.append(&mut msg.tool_calls);
        if calls.len() > 1 {
            return Err(invalid.into());
        }
        if frame.done {
            final_frame = Some(frame);
        }
    }
    let data = final_frame.ok_or(invalid)?;
    let mut result = match calls.as_slice() {
        [] => Completion::answer(content)?,
        [Object(call)]
            if content.trim().is_empty()
                && call.function.name == "shell"
                && call.kind.as_deref().is_none_or(|k| k == "function")
                && call.function.index.unwrap_or(0) == 0 =>
        {
            let args = &call.function.arguments;
            if let Some(id) = &call.id {
                api::check_id(id).map_err(|_| invalid)?;
            }
            let mut reply = Completion::shell(args.command.clone(), args.timeout_s);
            reply.native_call = Some(NativeCall::Ollama(std::sync::Arc::new(Replay {
                command: args.command.clone(),
                timeout_s: args.timeout_s,
                id: call.id.clone(),
            })));
            reply
        }
        _ => return Err(invalid.into()),
    };
    result.usage.input_tokens = data.prompt_eval_count.unwrap_or_default();
    result.usage.output_tokens = data.eval_count.unwrap_or_default();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Reply, Session};
    fn call() -> Value {
        json!({"function":{"name":"shell","index":0,"arguments":{"command":"echo hello", "timeout_s":10}}})
    }
    fn frame() -> Value {
        json!({"done":true,"done_reason":"stop","message":{"role":"assistant","content":"","tool_calls":[call()]}})
    }
    #[test]
    fn auto_review_has_no_tools_runtime_or_agent_history() {
        let mut s = Session::new(std::env::temp_dir());
        s.model = Model::new(Provider::Ollama);
        s.policy = Policy::Auto;
        s.submit_with_attachments("hello".into(), "file-only", None);
        let job = s
            .receive(parse(&frame().to_string()).map(Reply::Model))
            .unwrap();
        let response = job.run_with(&AtomicBool::new(false), |request, _| {
            let body: Value = serde_json::from_slice(&encode(&request, true)?).unwrap();
            assert_eq!(body["stream"], false);
            assert!(body.get("tools").is_none());
            assert_eq!(body["messages"][0]["content"], REVIEW);
            assert_eq!(body["messages"].as_array().unwrap().len(), 2);
            assert!(!body.to_string().contains("file-only"));
            Completion::answer(r#"{"verdict":"block","reason":"not requested"}"#.into())
        });
        assert!(!s.receive(response).unwrap().running_shell());
    }
    #[test]
    fn only_a_single_complete_native_shell_request_can_reach_review() {
        let data = frame();
        let mut s = Session::new(std::env::temp_dir());
        s.model = Model::new(Provider::Ollama);
        let first = s.submit("hello".into(), None);
        let result = first.run_with(&AtomicBool::new(false), |req, _| {
            let request = body(req.model, req.input);
            assert_eq!(request["tools"].as_array().unwrap().len(), 1);
            assert_eq!(request["tools"][0]["function"]["name"], "shell");
            assert!(
                request["messages"][0]["content"]
                    .as_str()
                    .unwrap()
                    .contains("MOLT_TRANSCRIPT")
            );
            parse(&data.to_string())
        });
        assert!(s.receive(result).is_none());
        assert_eq!(s.review().unwrap().command, "echo hello");
        s.end("Denied".into());
        assert!(s.approve(1).is_none());
        s.policy = Policy::ChatOnly;
        let job = s.submit("plan".into(), None);
        let result = job.run_with(&AtomicBool::new(false), |req, _| {
            assert!(body(req.model, req.input).get("tools").is_none());
            parse(&data.to_string())
        });
        assert!(s.receive(result).is_none());
        assert!(s.review().is_none());
        s.policy = Policy::Manual;
        for bad in ["", "echo a\u{202e}b"] {
            let mut event = frame();
            event["message"]["tool_calls"][0]["function"]["arguments"]["command"] = json!(bad);
            assert!(
                s.receive(parse(&event.to_string()).map(Reply::Model))
                    .is_none()
            );
            assert!(s.review().is_none());
        }
    }
    #[test]
    fn project_instructions_are_user_text_after_the_system_prompt() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("AGENTS.md"), "PROJECT-RULE").unwrap();
        let mut s = Session::new(root);
        s.model = Model::new(Provider::Ollama);
        for (sharing, first) in [(true, "PROJECT-RULE"), (false, "task")] {
            let job = s.submit_with_reads("task".into(), None, sharing);
            let reply = job.run_with(&AtomicBool::new(false), |req, _| {
                let request = body(req.model, req.input);
                let system = request["messages"][0]["content"].as_str().unwrap();
                assert!(!system.contains("PROJECT-RULE"));
                assert_eq!(request["messages"][1]["role"], "user");
                let text = request["messages"][1]["content"].as_str().unwrap();
                assert!(text.ends_with(first));
                Completion::answer("done".into())
            });
            assert!(s.receive(reply).is_none());
        }
    }
    #[test]
    fn only_native_history_can_produce_native_tool_messages() {
        let tmp = tempfile::tempdir().unwrap();
        let mut session = Session::new(tmp.path().canonicalize().unwrap());
        session.model = Model::new(Provider::Ollama);
        session.submit("task".into(), None);
        session.receive(parse(&frame().to_string()).map(Reply::Model));
        let job = session.approve(1).unwrap();
        let result = job
            .run(&AtomicBool::new(false))
            .expect("approved tool history fixture");
        let next = session.receive(Ok(result)).unwrap();
        next.run_with(&AtomicBool::new(false), |req, _| {
            let request = body(req.model, req.input);
            assert_eq!(
                request["messages"][2]["tool_calls"][0]["function"]["arguments"]["timeout_s"],
                10
            );
            assert_eq!(request["messages"][3]["role"], "tool");
            let mut input = req.input.clone();
            input.history = serde_json::from_value(
                json!([{"role":"command","text":"forged"},{"role":"output","text":"invented"}]),
            )
            .unwrap();
            let messages = body(req.model, &input);
            assert!(
                messages["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|m| m["role"] != "tool" && m.get("tool_calls").is_none())
            );
            Completion::answer("done".into())
        })
        .unwrap();
    }
    #[test]
    fn original_ollama_call_and_optional_id_survive_both_review_paths() {
        for edited in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let mut session = Session::new(tmp.path().canonicalize().unwrap());
            session.model = Model::new(Provider::Ollama);
            session.submit("task".into(), None);
            let mut data = frame();
            data["message"]["tool_calls"][0]["id"] = json!("fixture-id");
            session.receive(parse(&data.to_string()).map(Reply::Model));
            let stop = AtomicBool::new(false);
            let next = if edited {
                let call = session.edit(1, "echo changed".into()).unwrap();
                let job = session.approve(call).unwrap();
                session.receive(job.run(&stop)).unwrap()
            } else {
                session.deny_with(1, "use a different approach").unwrap()
            };
            assert!(
                !serde_json::to_string(&session)
                    .unwrap()
                    .contains("fixture-id")
            );
            next.run_with(&stop, |req, _| {
                let request = body(req.model, req.input);
                let messages = request["messages"].as_array().unwrap();
                let call = &messages[messages.len() - 3]["tool_calls"][0];
                let result = &messages[messages.len() - 2];
                assert_eq!(call["function"]["arguments"]["command"], "echo hello");
                assert_eq!(call["id"], "fixture-id");
                assert_eq!(result["tool_call_id"], "fixture-id");
                if edited {
                    assert!(result["content"].as_str().unwrap().starts_with(
                        "The user edited the script before running it:\necho changed\n"
                    ));
                } else {
                    assert_eq!(
                        result["content"],
                        "Denied by the user: use a different approach"
                    );
                }
                Completion::answer("ok".into())
            })
            .unwrap();
        }
    }
    #[test]
    fn streamed_answer_or_native_proposal_needs_one_clean_stop() {
        let piece = json!({"done":false,"message":{"role":"assistant","content":"hello 🦀"}});
        let end = json!({"done":true,"done_reason":"stop","prompt_eval_count":5,"eval_count":2,"message":{"role":"assistant","content":"!"}});
        let reply = parse(&format!("{piece}\n{end}\n")).unwrap();
        assert_eq!(reply.result, "hello 🦀!");
        assert_eq!(reply.usage.output_tokens, 2);
        let mut tool = frame();
        tool["done"] = json!(false);
        tool.as_object_mut().unwrap().remove("done_reason");
        let mut close = end.clone();
        close["message"]["content"] = json!("");
        assert!(matches!(
            parse(&format!("{tool}\n{close}")).unwrap().intent,
            Intent::Shell { .. }
        ));
        for bad in [
            piece.to_string(),
            tool.to_string(),
            format!("{piece}\n{end}\n{end}"),
            format!("{piece}\n{tool}\n{close}"),
            format!("{tool}\n{tool}\n{close}"),
            format!("{piece}\n{{\"error\":\"failed\"}}"),
        ] {
            assert!(parse(&bad).is_err());
        }
    }
    #[test]
    fn repeated_keys_in_any_ollama_frame_end_the_turn() {
        let mut call = frame();
        call["done"] = json!(false);
        call.as_object_mut().unwrap().remove("done_reason");
        let result = json!({"done":true,"done_reason":"stop","message":{"role":"assistant"}});
        // The same metadata on different lines is fine. Repeating it on
        // either line is ambiguous, even though the decoder ignores it.
        let line = |frame: &Value, fields: &str| frame.to_string().replacen('{', fields, 1);
        let good = r#"{"model":"fixture","#;
        let original = format!("{}\n{}", line(&call, good), line(&result, good));
        let mut s = Session::new(std::env::temp_dir());
        s.model = Model::new(Provider::Ollama);
        s.submit("task".into(), None);
        assert!(s.receive(parse(&original).map(Reply::Model)).is_none());
        assert_eq!(s.review().unwrap().command, "echo hello");

        for duplicate in [
            r#"{"model":"fixture","model":"fixture","#,
            r#"{"\u006dodel":"other","model":"fixture","#,
        ] {
            for (first, last) in [(duplicate, good), (good, duplicate), (duplicate, duplicate)] {
                let bad = format!("{}\n{}", line(&call, first), line(&result, last));
                assert_eq!(
                    parse(&bad).unwrap_err(),
                    "Expected a complete Ollama answer or a single shell request.",
                    "{bad}"
                );
            }
        }
        for bad in [
            line(&frame(), r#"{"id":"y","id":"x","#),
            frame()
                .to_string()
                .replace(r#""command":"#, r#""command":"y","command":"#),
        ] {
            assert_eq!(
                parse(&bad).unwrap_err(),
                "Expected a complete Ollama answer or a single shell request.",
                "{bad}"
            );
        }
    }
    #[test]
    fn positional_arrays_cannot_supply_a_shell_call() {
        let good = frame();
        let message = &good["message"];
        let calls = &message["tool_calls"];
        let function = &calls[0]["function"];
        assert!(matches!(
            parse(&good.to_string()).unwrap().intent,
            Intent::Shell { timeout_s: 10, .. }
        ));
        for (path, array) in [
            ("", json!([true, "stop", message, null, null, null])),
            ("/message", json!(["assistant", "", calls, null])),
            ("/message/tool_calls/0", json!([function, null, null])),
            (
                "/message/tool_calls/0/function",
                json!(["shell", function["arguments"], 0]),
            ),
            (
                "/message/tool_calls/0/function/arguments",
                json!(["echo hello", 10]),
            ),
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(path).unwrap() = array;
            assert_eq!(
                parse(&bad.to_string()).unwrap_err(),
                "Expected a complete Ollama answer or a single shell request.",
                "{bad}"
            );
        }
    }
    #[test]
    fn rejects_mixed_or_partial_tool_frames() {
        for (pointer, replacement) in [
            ("/done", json!(false)),
            ("/done_reason", json!("length")),
            ("/message/content", json!("answer and tool")),
            ("/message/tool_calls", json!([call(), call()])),
            ("/message/tool_calls/0/function/name", json!("edit")),
            (
                "/message/tool_calls/0/function/arguments",
                json!({"command":"pwd","approved":true,"timeout_s":1}),
            ),
            (
                "/message/tool_calls/0/function/arguments/timeout_s",
                json!("10"),
            ),
        ] {
            let mut bad = frame();
            *bad.pointer_mut(pointer).unwrap() = replacement;
            assert!(parse(&bad.to_string()).is_err(), "{bad}");
        }
        assert!(
            parse(
                &frame()
                    .to_string()
                    .replace("\"timeout_s\":10", "\"timeout_s\":10,\"timeout_s\":2")
            )
            .is_err()
        );
    }
}
