use super::*;

pub(super) fn body(model: &str, input: Vec<Value>, tools: Option<u64>, prompt: &str) -> Value {
    let mut data = json!({"model":model,"instructions":prompt,"input":input,"store":false,"stream":false,"include":["reasoning.encrypted_content"]});
    if let Some(max_s) = tools {
        data["tools"] = json!([{"type":"function","name":"shell","description":DESCRIPTION,"parameters":parameters(max_s),"strict":true}]);
        data["parallel_tool_calls"] = false.into();
    }
    data
}
pub(super) fn replay(
    messages: &mut Vec<Value>,
    id: &str,
    reasoning: &[Value],
    args: &Args,
    result: &str,
    plan: bool,
) {
    messages.extend_from_slice(reasoning);
    let mut call = json!({"type":"function_call","call_id":id,"name":"shell","arguments":json!(args).to_string()});
    if plan {
        call["namespace"] = "molt".into();
    }
    messages.push(call);
    messages.push(json!({"type":"function_call_output","call_id":id,"output":result}));
}
#[derive(Deserialize)]
struct Frame {
    status: String,
    output: Vec<Object<Item>>,
    usage: Option<Object<Counts>>,
    error: Option<Value>,
    refusal: Option<Value>,
    incomplete_details: Option<Value>,
}
#[derive(Deserialize)]
struct Counts {
    input_tokens: u64,
    output_tokens: u64,
    input_tokens_details: Option<Object<InputDetails>>,
    output_tokens_details: Option<Object<OutputDetails>>,
}
#[derive(Deserialize)]
struct InputDetails {
    #[serde(default)]
    cached_tokens: u64,
}
#[derive(Deserialize)]
struct OutputDetails {
    reasoning_tokens: Option<u64>,
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Item {
    Reasoning {
        encrypted_content: Option<String>,
    },
    FunctionCall {
        call_id: String,
        name: String,
        namespace: Option<String>,
        arguments: String,
        status: Option<String>,
    },
    Message {
        phase: Option<String>,
        role: String,
        status: String,
        content: Vec<Object<Part>>,
    },
}
#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type")]
    kind: String,
    text: String,
}
pub(super) fn parse(model: &Model, text: &str) -> Result<Completion, String> {
    let data: Frame = serde_json::from_str(text).map_err(|_| INVALID)?;
    if data.status != "completed"
        || data.error.is_some()
        || data.refusal.is_some()
        || data.incomplete_details.is_some()
    {
        return Err(INVALID.into());
    }
    let mut reasoning = vec![];
    let mut items = data.output.into_iter();
    let mut reply = loop {
        let Object(item) = items.next().ok_or(INVALID)?;
        match item {
            Item::Reasoning { encrypted_content } => {
                if let Some(blob) = encrypted_content {
                    reasoning
                        .push(json!({"type":"reasoning","encrypted_content":blob,"summary":[]}));
                }
            }
            Item::FunctionCall {
                call_id,
                name,
                namespace,
                arguments,
                status,
            } if name == "shell"
                && namespace.as_deref()
                    == (model.provider == Provider::OpenAI).then_some("molt")
                && status.as_deref().is_none_or(|s| s == "completed") =>
            {
                check_id(&call_id)?;
                let args = serde_json::from_str(&arguments).map_err(|_| INVALID)?;
                break shell(model, args, Correlation::Responses { call_id, reasoning });
            }
            Item::Message {
                phase,
                role,
                status,
                content,
            } if role == "assistant" && status == "completed" => {
                if content.iter().any(|Object(p)| p.kind != "output_text") {
                    return Err(INVALID.into());
                }
                match phase.as_deref() {
                    Some("commentary")
                        if !content.is_empty()
                            && content.iter().any(|Object(p)| !p.text.trim().is_empty()) =>
                    {
                        continue;
                    }
                    // Some models send unlabelled text before a call.
                    None if matches!(
                        items.as_slice().last(),
                        Some(Object(Item::FunctionCall { .. }))
                    ) =>
                    {
                        continue;
                    }
                    Some("final_answer") | None => (),
                    _ => return Err(INVALID.into()),
                }
                break Completion::answer(
                    content
                        .into_iter()
                        .map(|Object(p)| p.text)
                        .collect::<Vec<_>>()
                        .join("\n"),
                )?;
            }
            _ => return Err(INVALID.into()),
        }
    };
    if items.next().is_some() {
        return Err(INVALID.into());
    }
    let Some(Object(u)) = data.usage else {
        // A compact ChatGPT completion may omit usage. Leave it unpriced;
        // never infer counts from the preview or relax API/tool validation.
        if model.provider == Provider::OpenAI && matches!(reply.intent, Intent::Answer) {
            return Ok(reply);
        }
        return Err(INVALID.into());
    };
    reply.usage = Usage::inclusive(
        u.input_tokens,
        u.output_tokens,
        u.input_tokens_details
            .map_or(0, |Object(d)| d.cached_tokens),
        u.output_tokens_details
            .and_then(|Object(d)| d.reasoning_tokens),
    )?;
    Ok(reply)
}
