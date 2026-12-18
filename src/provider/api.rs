//! Non-streaming API protocols. The person running the local gateway owns upstream
//! authentication. Nothing here reads a key, a provider CLI or a project file.
use super::*;
use crate::agent::{Input, Policy, Request, Role};
use std::sync::Arc;
mod gemini;
mod messages;
mod responses;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Protocol {
    Anthropic,
    OpenAI,
    Gemini,
}
impl Protocol {
    pub const ALL: [Self; 3] = [Self::Anthropic, Self::OpenAI, Self::Gemini];
    pub fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic API",
            Self::OpenAI => "OpenAI API",
            Self::Gemini => "Gemini API",
        }
    }
    pub fn path(self, id: &str) -> String {
        match self {
            Self::Anthropic => "/v1/messages".into(),
            Self::OpenAI => "/v1/responses".into(),
            Self::Gemini => format!("/v1beta/models/{id}:generateContent"),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gateway {
    pub protocol: Protocol,
    pub port: u16,
}
impl Gateway {
    pub fn model(self, id: &str) -> Result<Model, String> {
        if !self.valid_id(id) {
            return Err("Provide a nonzero port and a plain model ID, not a URL or key.".into());
        }
        Ok(Model {
            provider: Provider::Api(self),
            id: id.into(),
            effort: "auto".into(),
            ultracode: false,
        })
    }
    pub(super) fn valid_id(self, id: &str) -> bool {
        self.port != 0
            && id.len() <= 128
            && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            && !id.starts_with("sk-")
            && !id.starts_with("AIza")
    }
}

// Opaque replay state belongs to a real result only. Never serialize it to disk
// or to the editable transcript, and never accept a raw message as a replay.
#[derive(Clone, Debug)]
pub(crate) struct NativeCall(Arc<Replay>);
#[derive(Debug)]
struct Replay {
    model: Model,
    args: Args,
    correlation: Correlation,
}
#[derive(Debug)]
enum Correlation {
    Messages(String),
    Responses {
        call_id: String,
        reasoning: Vec<Value>,
    },
    Gemini {
        id: Option<String>,
        signature: Option<String>,
    },
}
// Serde's default struct visitor also accepts a positional JSON array. The
// shell schema only permits objects, including inside stringified arguments.
#[derive(Serialize, Debug)]
struct Args {
    command: String,
    timeout_s: u64,
}
impl<'de> Deserialize<'de> for Args {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            command: String,
            timeout_s: u64,
        }
        struct Object;
        impl<'de> serde::de::Visitor<'de> for Object {
            type Value = Args;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a shell argument object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Args, A::Error> {
                let fields =
                    Fields::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(Args {
                    command: fields.command,
                    timeout_s: fields.timeout_s,
                })
            }
        }
        d.deserialize_map(Object)
    }
}
fn parameters() -> Value {
    json!({"type":"object","properties":{"command":{"type":"string"},"timeout_s":{"type":"integer","minimum":1,"maximum":600}},"required":["command","timeout_s"],"additionalProperties":false})
}
const DESCRIPTION: &str = "Propose one script for the indicated shell in the working directory.";
const INVALID: &str =
    "Expected one complete API answer or a single valid shell call. No command was approved.";
fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 256 || !id.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(INVALID.into());
    }
    Ok(())
}
fn shell(model: &Model, args: Args, correlation: Correlation) -> Completion {
    let mut reply = Completion::shell(args.command.clone(), args.timeout_s);
    reply.native_call = Some(NativeCall(Arc::new(Replay {
        model: model.clone(),
        args,
        correlation,
    })));
    reply
}
fn message(protocol: Protocol, assistant: bool, text: &str) -> Value {
    let role = if assistant { "assistant" } else { "user" };
    if protocol == Protocol::Gemini {
        json!({"role":if assistant {"model"} else {"user"},"parts":[{"text":text}]})
    } else {
        json!({"role":role,"content":text})
    }
}
fn history(protocol: Protocol, model: &Model, input: &Input) -> Vec<Value> {
    let mut messages = Vec::new();
    let mut entries = input.history.iter().peekable();
    while let Some(item) = entries.next() {
        if let Some(NativeCall(call)) = &item.native_call
            && call.model == *model
            && item.role == Role::Command
            && let Some(output) = entries.next_if(|e| e.role == Role::Output)
        {
            match &call.correlation {
                Correlation::Messages(id) => {
                    messages::replay(&mut messages, id, &call.args, &output.text)
                }
                Correlation::Responses { call_id, reasoning } => {
                    responses::replay(&mut messages, call_id, reasoning, &call.args, &output.text)
                }
                Correlation::Gemini { id, signature } => gemini::replay(
                    &mut messages,
                    id.as_deref(),
                    signature.as_deref(),
                    &call.args,
                    &output.text,
                ),
            }
        } else if matches!(item.role, Role::Assistant | Role::User) {
            messages.push(message(protocol, item.role == Role::Assistant, &item.text));
        } else {
            messages.push(message(protocol, false, &json!(item).to_string()));
        }
    }
    let runtime = json!({"mode":input.mode,"shell":input.shell,"cwd":input.cwd,"memory":input.memory,"meter":input.meter,"calls_left":input.calls_left});
    messages.push(message(
        protocol,
        false,
        &format!("[Molt runtime] {runtime}"),
    ));
    messages
}
fn encode(protocol: Protocol, model: &Model, input: &Input) -> Result<Vec<u8>, String> {
    let messages = history(protocol, model, input);
    let tools = input.mode != Policy::Plan.label();
    let data = match protocol {
        Protocol::Anthropic => messages::body(&model.id, messages, tools),
        Protocol::OpenAI => responses::body(&model.id, messages, tools),
        Protocol::Gemini => gemini::body(messages, tools),
    };
    let bytes = serde_json::to_vec(&data).map_err(|_| INVALID)?;
    if bytes.len() > 2_000_000 {
        return Err("API request exceeds the context limit.".into());
    }
    Ok(bytes)
}
fn decode(protocol: Protocol, model: &Model, text: &str) -> Result<Completion, String> {
    if !text.trim_start().starts_with('{') || text.len() > 1_048_576 || text.contains('\u{fffd}') {
        return Err(INVALID.into());
    }
    match protocol {
        Protocol::Anthropic => messages::parse(model, text),
        Protocol::OpenAI => responses::parse(model, text),
        Protocol::Gemini => gemini::parse(model, text),
    }
}

pub(super) fn ask(
    gateway: Gateway,
    request: Request<'_>,
    stop: &AtomicBool,
) -> Result<Completion, String> {
    let model = request.model;
    if model.provider != Provider::Api(gateway)
        || !model.valid()
        || !model.authorized(request.consent)
    {
        return Err("API destination not confirmed.".into());
    }
    let body = encode(gateway.protocol, model, request.input)?;
    let url = format!(
        "http://127.0.0.1:{}{}",
        gateway.port,
        gateway.protocol.path(&model.id)
    );
    let mut cmd = local_client()?;
    cmd.args([
        "--proto",
        "=http",
        "--max-redirs",
        "0",
        "--header",
        "Content-Type: application/json",
        "--write-out",
        "\n%{http_code}",
        "--data-binary",
        "@-",
    ]);
    if gateway.protocol == Protocol::Anthropic {
        cmd.args(["--header", "anthropic-version: 2023-06-01"]);
    }
    cmd.arg(url);
    let out = capture(cmd, Some(body), 1_048_580, Duration::from_secs(300), stop)
        .map_err(|e| format!("Local API gateway: {e}"))?;
    // Server and curl output may contain private upstream diagnostics. Keep it out of history.
    let Some((text, "200")) = out
        .stdout
        .rsplit_once('\n')
        .filter(|_| out.status.success())
    else {
        return Err(format!(
            "{} request failed. Check the gateway on port {} and model access. No retry or fallback.",
            gateway.protocol.name(),
            gateway.port
        ));
    };
    let reply = decode(gateway.protocol, model, text)?;
    if let Some(call) = &reply.native_call
        && let Some(id) = call.id()
        && request.input.history.iter().any(|entry| {
            entry
                .native_call
                .as_ref()
                .is_some_and(|old| old.0.model == *model && old.id() == Some(id))
        })
    {
        return Err("API repeated a tool call ID. No new command was approved.".into());
    }
    Ok(reply)
}
impl NativeCall {
    fn id(&self) -> Option<&str> {
        match &self.0.correlation {
            Correlation::Messages(id) | Correlation::Responses { call_id: id, .. } => Some(id),
            Correlation::Gemini { id, .. } => id.as_deref(),
        }
    }
}
