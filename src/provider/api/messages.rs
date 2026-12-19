use super::*;

pub(super) fn body(model: &str, messages: Vec<Value>, tools: Option<u64>, prompt: &str) -> Value {
    let mut data =
        json!({"model":model,"system":prompt,"messages":messages,"max_tokens":8192,"stream":false});
    if let Some(max_s) = tools {
        data["tools"] =
            json!([{"name":"shell","description":DESCRIPTION,"input_schema":parameters(max_s)}]);
        data["tool_choice"] = json!({"type":"auto","disable_parallel_tool_use":true});
    }
    data
}
pub(super) fn replay(
    messages: &mut Vec<Value>,
    id: &str,
    thinking: &[Value],
    args: &Args,
    result: &str,
) {
    let mut content = thinking.to_vec();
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
    content: Vec<Block>,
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
    let frame: Frame = serde_json::from_str(text).map_err(|_| INVALID)?;
    if frame.kind != "message" || frame.role != "assistant" || frame.error.is_some() {
        return Err(INVALID.into());
    }
    // Anthropic requires the signed prefix when returning a tool result. It is
    // opaque transport state, never part of the visible or editable transcript.
    let mut thinking = vec![];
    let mut blocks = frame.content.into_iter().peekable();
    while let Some(block) =
        blocks.next_if(|b| matches!(b, Block::Thinking { .. } | Block::RedactedThinking { .. }))
    {
        thinking.push(match block {
            Block::Thinking {
                thinking,
                signature,
            } if !signature.is_empty() => {
                json!({"type":"thinking","thinking":thinking,"signature":signature})
            }
            Block::RedactedThinking { data } if !data.is_empty() => {
                json!({"type":"redacted_thinking","data":data})
            }
            _ => return Err(INVALID.into()),
        });
    }
    let mut reply = match frame.stop_reason.as_str() {
        "end_turn" => {
            let mut parts = vec![];
            for block in blocks {
                let Block::Text { text } = block else {
                    return Err(INVALID.into());
                };
                parts.push(text);
            }
            Completion::answer(parts.join("\n"))?
        }
        "tool_use" if blocks.len() == 1 => {
            let Some(Block::ToolUse { id, name, input }) = blocks.next() else {
                return Err(INVALID.into());
            };
            if name != "shell" {
                return Err(INVALID.into());
            }
            check_id(&id)?;
            shell(model, input, Correlation::Messages { id, thinking })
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
