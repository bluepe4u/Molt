use super::*;

pub(super) fn body(model: &str, messages: Vec<Value>, tools: bool) -> Value {
    let mut data = json!({"model":model,"system":RUNTIME,"messages":messages,"max_tokens":8192,"stream":false});
    if tools {
        data["tools"] =
            json!([{"name":"shell","description":DESCRIPTION,"input_schema":parameters()}]);
        data["tool_choice"] = json!({"type":"auto","disable_parallel_tool_use":true});
    }
    data
}
pub(super) fn replay(messages: &mut Vec<Value>, id: &str, args: &Args, result: &str) {
    messages.push(json!({"role":"assistant","content":[{"type":"tool_use","id":id,"name":"shell","input":args}]}));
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
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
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
    let mut frame: Frame = serde_json::from_str(text).map_err(|_| INVALID)?;
    if frame.kind != "message" || frame.role != "assistant" || frame.error.is_some() {
        return Err(INVALID.into());
    }
    let mut reply = match frame.stop_reason.as_str() {
        "end_turn" => {
            let mut parts = vec![];
            for block in frame.content {
                let Block::Text { text } = block else {
                    return Err(INVALID.into());
                };
                parts.push(text);
            }
            Completion::answer(parts.join("\n"))?
        }
        "tool_use" if frame.content.len() == 1 => {
            let Some(Block::ToolUse { id, name, input }) = frame.content.pop() else {
                return Err(INVALID.into());
            };
            if name != "shell" {
                return Err(INVALID.into());
            }
            check_id(&id)?;
            shell(model, input, Correlation::Messages(id))
        }
        _ => return Err(INVALID.into()),
    };
    let u = frame.usage;
    reply.usage = Usage {
        input_tokens: u.input_tokens,
        output_tokens: u.output_tokens,
        cache_read_input_tokens: u.cache_read_input_tokens,
        cache_creation_input_tokens: u.cache_creation_input_tokens,
    };
    Ok(reply)
}
