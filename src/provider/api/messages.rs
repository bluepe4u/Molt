use super::*;

const CUT: &str = "The reply reached the output limit and was cut off. It was discarded and no command was approved.";

// Thinking counts toward the limit. Streamed replies get more room because a
// complete reply sends nothing until it ends. Unknown models keep a low value.
fn max_tokens(model: &Model, streaming: bool) -> u64 {
    let room = if streaming { 64_000 } else { 16_000 };
    model.profile().map_or(8192, |p| p.output.min(room))
}
pub(super) fn body(
    model: &Model,
    messages: Vec<Value>,
    tools: Option<u64>,
    prompt: &str,
    streaming: bool,
) -> Value {
    let mut data = json!({"model":model.id,"system":prompt,"messages":messages,
        "max_tokens":max_tokens(model, streaming),"stream":false});
    if let Some(max_s) = tools {
        data["tools"] =
            json!([{"name":"shell","description":DESCRIPTION,"input_schema":parameters(max_s)}]);
        data["tool_choice"] = json!({"type":"auto","disable_parallel_tool_use":true});
    }
    data
}
/// Cache the fixed prefix (tools and system) and the history so far. The last
/// message is the new runtime status. Nothing follows it yet, so it stays outside.
pub(super) fn cache(data: &mut Value) {
    let mark = json!({"type":"ephemeral"});
    data["system"] = json!([{"type":"text","text":data["system"],"cache_control":mark}]);
    let Some([.., last, _]) = data["messages"].as_array_mut().map(Vec::as_mut_slice) else {
        return;
    };
    let content = &mut last["content"];
    if let Some(text) = content.as_str() {
        // The API rejects a marker on blank text.
        if !text.trim().is_empty() {
            *content = json!([{"type":"text","text":text,"cache_control":mark}]);
        }
    } else if let Some(block) = content.as_array_mut().and_then(|c| c.last_mut()) {
        block["cache_control"] = mark;
    }
}
/// Signed thinking is returned only after the unchanged messages it followed.
/// Otherwise the API can refuse the request, so the call goes back without it.
pub(super) fn replay(
    messages: &mut Vec<Value>,
    id: &str,
    prefix: &[Value],
    unchanged: bool,
    args: &Args,
    result: &str,
) {
    let mut content: Vec<_> = prefix
        .iter()
        .filter(|block| unchanged || block["type"] == "text")
        .cloned()
        .collect();
    content.push(json!({"type":"tool_use","id":id,"name":"shell","input":args}));
    messages.push(json!({"role":"assistant","content":content}));
    messages.push(
        json!({"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":result}]}),
    );
}
#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "type")]
    kind: String,
    role: String,
    stop_reason: String,
    content: Vec<Object<Block>>,
    #[serde(deserialize_with = "object")]
    usage: Counts,
    error: Option<Value>,
}
#[derive(Deserialize)]
struct Counts {
    input_tokens: u64,
    output_tokens: u64,
    reasoning_tokens: Option<u64>,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    Thinking {
        thinking: String,
        signature: String,
    },
    RedactedThinking {
        data: String,
    },
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Args,
    },
}
pub(super) fn parse(model: &Model, text: &str) -> Result<Completion, String> {
    // A cut reply can end inside a call, so check before reading its blocks.
    let data: Value = serde_json::from_str(text).map_err(|_| INVALID)?;
    if data["type"] == "message" && data["stop_reason"] == "max_tokens" {
        return Err(CUT.into());
    }
    let frame: Frame = serde_json::from_str(text).map_err(|_| INVALID)?;
    if frame.kind != "message" || frame.role != "assistant" || frame.error.is_some() {
        return Err(INVALID.into());
    }
    // Anthropic requires the signed prefix, unchanged and in order, when returning
    // a tool result. Text beside the call is part of it. This is opaque transport
    // state, never part of the visible or editable transcript.
    let mut prefix = vec![];
    let mut texts = vec![];
    let mut call = None;
    for Object(block) in frame.content {
        if call.is_some() {
            return Err(INVALID.into());
        }
        match block {
            Block::Thinking {
                thinking,
                signature,
            } if !signature.is_empty() => {
                prefix.push(json!({"type":"thinking","thinking":thinking,"signature":signature}))
            }
            Block::RedactedThinking { data } if !data.is_empty() => {
                prefix.push(json!({"type":"redacted_thinking","data":data}))
            }
            Block::Text { text } => {
                if !text.trim().is_empty() {
                    prefix.push(json!({"type":"text","text":text}));
                }
                texts.push(text);
            }
            Block::ToolUse { id, name, input } if name == "shell" => call = Some((id, input)),
            _ => return Err(INVALID.into()),
        }
    }
    let mut reply = match (frame.stop_reason.as_str(), call) {
        ("end_turn", None) => Completion::answer(texts.join("\n"))?,
        ("tool_use", Some((id, input))) => {
            check_id(&id)?;
            shell(model, input, Correlation::Messages { id, prefix })
        }
        _ => return Err(INVALID.into()),
    };
    let u = frame.usage;
    if u.reasoning_tokens.is_some_and(|n| n > u.output_tokens) {
        return Err(INVALID.into());
    }
    reply.usage = Usage {
        input_tokens: u.input_tokens,
        output_tokens: u.output_tokens,
        reasoning_tokens: u.reasoning_tokens,
        cache_read_input_tokens: u.cache_read_input_tokens,
        cache_creation_input_tokens: u.cache_creation_input_tokens,
    };
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_limit_follows_the_catalog_and_transport() {
        let p = Protocol::Anthropic;
        let gateway = Gateway {
            protocol: p,
            port: 8181,
        };
        for model in [
            p.direct("claude-opus-5-5").unwrap(),
            gateway.model("claude-opus-5-5").unwrap(),
        ] {
            assert_eq!(max_tokens(&model, true), 64_000);
            assert_eq!(max_tokens(&model, false), 16_000);
        }
        assert_eq!(max_tokens(&p.direct("custom").unwrap(), true), 8192);
        for profile in p.profiles() {
            assert!(max_tokens(&p.direct(profile.id).unwrap(), true) <= profile.output);
        }
    }
    #[test]
    fn interleaved_thinking_and_text_keep_their_order() {
        let model = Protocol::Anthropic.direct("claude-opus-5-5").unwrap();
        let think = |s: &str| json!({"type":"thinking","thinking":"","signature":s});
        let content = json!([think("a"), {"type":"text","text":"note"}, {"type":"text","text":" "}, think("b"),
            {"type":"tool_use","id":"id","name":"shell","input":{"command":"pwd","timeout_s":3}}]);
        let frame = json!({"type":"message","role":"assistant","stop_reason":"tool_use","content":content,"usage":{"input_tokens":1,"output_tokens":1}});
        let reply = parse(&model, &frame.to_string()).unwrap();
        let Some(NativeCall::Api(call)) = reply.native_call else {
            panic!("native call")
        };
        let Correlation::Messages { prefix, .. } = &call.correlation else {
            panic!("Claude call")
        };
        // The API rejects blank text, so only that block is left out.
        assert_eq!(
            *prefix,
            [think("a"), json!({"type":"text","text":"note"}), think("b")]
        );
    }
}
