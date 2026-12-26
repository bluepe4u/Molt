use super::*;

pub(super) fn body(contents: Vec<Value>, tools: Option<u64>, prompt: &str) -> Value {
    let mut data = json!({"systemInstruction":{"parts":[{"text":prompt}]},"contents":contents});
    if let Some(max_s) = tools {
        data["tools"] = json!([{"functionDeclarations":[{"name":"shell","description":DESCRIPTION,"parametersJsonSchema":parameters(max_s)}]}]);
    }
    data
}
pub(super) fn replay(
    messages: &mut Vec<Value>,
    id: Option<&str>,
    signature: Option<&str>,
    args: &Args,
    result: &str,
) {
    let mut call = json!({"functionCall":{"name":"shell","args":args}});
    let mut output = json!({"functionResponse":{"name":"shell","response":{"output":result}}});
    if let Some(id) = id {
        call["functionCall"]["id"] = id.into();
        output["functionResponse"]["id"] = id.into();
    }
    if let Some(sig) = signature {
        call["thoughtSignature"] = sig.into();
    }
    messages.push(json!({"role":"model","parts":[call]}));
    messages.push(json!({"role":"user","parts":[output]}));
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    candidates: Vec<Object<Candidate>>,
    #[serde(deserialize_with = "object")]
    usage_metadata: Counts,
    error: Option<Value>,
    prompt_feedback: Option<Object<Value>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Counts {
    prompt_token_count: u64,
    total_token_count: u64,
    #[serde(default)]
    cached_content_token_count: u64,
    #[serde(default)]
    tool_use_prompt_token_count: u64,
    thoughts_token_count: Option<u64>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Candidate {
    finish_reason: String,
    #[serde(deserialize_with = "object")]
    content: Content,
}
#[derive(Deserialize)]
struct Content {
    role: String,
    parts: Vec<Object<Part>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Part {
    text: Option<String>,
    function_call: Option<Object<Function>>,
    thought_signature: Option<String>,
    #[serde(default)]
    thought: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Function {
    name: String,
    args: Args,
    id: Option<String>,
}
pub(super) fn parse(model: &Model, text: &str) -> Result<Completion, String> {
    let mut frame: Frame = serde_json::from_str(text).map_err(|_| INVALID)?;
    if frame.error.is_some()
        || frame.candidates.len() != 1
        || frame
            .prompt_feedback
            .is_some_and(|Object(v)| !v["blockReason"].is_null())
    {
        return Err(INVALID.into());
    }
    let Object(candidate) = frame.candidates.pop().ok_or(INVALID)?;
    if candidate.finish_reason != "STOP" || candidate.content.role != "model" {
        return Err(INVALID.into());
    }
    let mut parts = candidate.content.parts;
    let mut reply = if parts
        .last()
        .is_some_and(|Object(p)| p.function_call.is_some())
    {
        let Object(part) = parts.pop().ok_or(INVALID)?;
        // Text or thoughts may come before the only call.
        if parts
            .iter()
            .any(|Object(p)| p.function_call.is_some() || p.text.is_none())
        {
            return Err(INVALID.into());
        }
        let Object(call) = part.function_call.ok_or(INVALID)?;
        if call.name != "shell" || part.text.is_some() || part.thought {
            return Err(INVALID.into());
        }
        if let Some(id) = &call.id {
            check_id(id)?;
        }
        shell(
            model,
            call.args,
            Correlation::Gemini {
                id: call.id,
                signature: part.thought_signature,
            },
        )
    } else {
        let mut texts = vec![];
        for Object(part) in parts {
            if part.function_call.is_some() {
                return Err(INVALID.into());
            }
            if !part.thought {
                texts.push(part.text.ok_or(INVALID)?);
            }
        }
        Completion::answer(texts.join("\n"))?
    };
    let counts = frame.usage_metadata;
    let input = counts
        .prompt_token_count
        .checked_add(counts.tool_use_prompt_token_count)
        .ok_or(INVALID)?;
    let output = counts.total_token_count.checked_sub(input).ok_or(INVALID)?;
    reply.usage = Usage::inclusive(
        input,
        output,
        counts.cached_content_token_count,
        counts.thoughts_token_count,
    )?;
    Ok(reply)
}
