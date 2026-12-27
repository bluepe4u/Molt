//! Common native protocols for keyless loopback and separately confirmed hosted HTTPS.
mod catalog;
mod hosted;
mod plan;
use super::*;
use crate::agent::{Input, Policy, Request, Role};
pub use catalog::Profile;
use catalog::configure;
pub use hosted::{KeyAction, verify};
pub use plan::{PlanAction, PlanStatus, plan_connection};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
mod gemini;
mod messages;
mod responses;
mod sse;
mod transport;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Protocol {
    Anthropic,
    OpenAI,
    Gemini,
}
impl Protocol {
    pub(super) fn default_reviewer(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-haiku-5-5",
            Self::OpenAI => "gpt-6-luna",
            Self::Gemini => "gemini-3.5-flash-lite",
        }
    }
    pub const ALL: [Self; 3] = [Self::Anthropic, Self::OpenAI, Self::Gemini];
    pub fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic API",
            Self::OpenAI => "OpenAI API",
            Self::Gemini => "Gemini API",
        }
    }
    pub fn stream_path(self, id: &str) -> String {
        if self == Self::Gemini {
            format!("/v1beta/models/{id}:streamGenerateContent?alt=sse")
        } else {
            self.path(id)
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
        self.port != 0 && valid_id(id)
    }
}
pub(super) fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && !id.starts_with("sk-")
        && !id.starts_with("AIza")
        && !id.starts_with("AQ.")
}

// Opaque replay state belongs to a real result only. Never serialize it to disk
// or to the editable transcript, and never accept a raw message as a replay.
#[derive(Debug)]
pub(crate) struct Replay {
    model: Model,
    args: Args,
    correlation: Correlation,
    /// Claude only.
    sent: Option<Sent>,
}
/// The request that produced a call. Claude's signed thinking is valid only after
/// the same tools and messages, including the runtime status that ended them.
#[derive(Debug)]
struct Sent {
    count: usize,
    digest: u64,
    status: String,
}
/// Digest of a growing message list. Each message is read once.
struct Digest {
    hasher: DefaultHasher,
    count: usize,
}
impl Digest {
    fn new(tools: Option<u64>) -> Self {
        let mut hasher = DefaultHasher::new();
        tools.hash(&mut hasher);
        Self { hasher, count: 0 }
    }
    /// Cover the first `count` messages, or nothing if that is not possible.
    fn at(&mut self, messages: &[Value], count: usize) -> Option<u64> {
        for message in messages.get(self.count..count)? {
            message.to_string().hash(&mut self.hasher);
        }
        self.count = count;
        Some(self.hasher.finish())
    }
}
#[derive(Debug)]
enum Correlation {
    Messages {
        id: String,
        /// Thinking and text blocks that came before the call, in order.
        prefix: Vec<Value>,
    },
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
fn parameters(max_s: u64) -> Value {
    json!({"type":"object","properties":{"command":{"type":"string"},"timeout_s":{"type":"integer","minimum":1,"maximum":max_s}},"required":["command","timeout_s"],"additionalProperties":false})
}
const DESCRIPTION: &str = "Propose one script for the indicated shell in the working directory.";
const INVALID: &str =
    "Expected one complete API answer or a single valid shell call. No command was approved.";
pub(super) fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 256 || !id.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(INVALID.into());
    }
    Ok(())
}
fn shell(model: &Model, args: Args, correlation: Correlation) -> Completion {
    let mut reply = Completion::shell(args.command.clone(), args.timeout_s);
    reply.native_call = Some(NativeCall::Api(Arc::new(Replay {
        model: model.clone(),
        args,
        correlation,
        sent: None,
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
fn history(
    protocol: Protocol,
    model: &Model,
    input: &Input,
    tools: Option<u64>,
) -> (Vec<Value>, Option<Sent>) {
    let mut messages = Vec::new();
    let mut digest = Digest::new(tools);
    // First, so an unchanged file stays inside the part providers can cache.
    if let Some(text) = &input.project_instructions {
        messages.push(message(protocol, false, text));
    }
    let mut entries = input.history.iter().peekable();
    while let Some(item) = entries.next() {
        if let Some(NativeCall::Api(call)) = &item.native_call
            && call.model == *model
            && item.role == Role::Command
            && let Some(output) = entries.next_if(|e| e.role == Role::Output)
        {
            match &call.correlation {
                Correlation::Messages { id, prefix } => {
                    let sent = call
                        .sent
                        .as_ref()
                        .filter(|s| digest.at(&messages, s.count) == Some(s.digest));
                    // A notice added since that request goes after the result.
                    let late = sent.map_or(vec![], |s| messages.split_off(s.count));
                    if let Some(sent) = sent {
                        messages.push(message(protocol, false, &sent.status));
                    }
                    let unchanged = sent.is_some();
                    messages::replay(
                        &mut messages,
                        id,
                        prefix,
                        unchanged,
                        &call.args,
                        &output.text,
                    );
                    messages.extend(late);
                }
                Correlation::Responses { call_id, reasoning } => responses::replay(
                    &mut messages,
                    call_id,
                    reasoning,
                    &call.args,
                    &output.text,
                    model.provider == Provider::OpenAI,
                ),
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
    let status = input.runtime();
    let last = message(protocol, false, &status);
    let count = messages.len();
    let sent = (protocol == Protocol::Anthropic)
        .then(|| digest.at(&messages, count))
        .flatten()
        .map(|digest| Sent {
            count,
            digest,
            status,
        });
    messages.push(last);
    (messages, sent)
}
fn encode(
    protocol: Protocol,
    model: &Model,
    request: &Request<'_>,
    streaming: bool,
) -> Result<(Vec<u8>, Option<Sent>), String> {
    let tools = (request.review.is_none() && request.input.mode != Policy::ChatOnly.label())
        .then_some(request.limits.command_timeout_max_s);
    let (prompt, (messages, sent)) = if request.review.is_some() {
        let text = std::str::from_utf8(&request.encoded).map_err(|_| INVALID)?;
        (REVIEW, (vec![message(protocol, false, text)], None))
    } else {
        (RUNTIME, history(protocol, model, request.input, tools))
    };
    let mut data = match protocol {
        Protocol::Anthropic => messages::body(model, messages, tools, prompt, streaming),
        Protocol::OpenAI => responses::body(&model.id, messages, tools, prompt),
        Protocol::Gemini => gemini::body(messages, tools, prompt),
    };
    if protocol == Protocol::Anthropic && request.review.is_none() {
        messages::cache(&mut data);
    }
    if model.provider == Provider::OpenAI {
        // Use one explicit tool namespace. Plan requests require SSE even headlessly.
        data["stream"] = true.into();
        if tools.is_some() {
            let functions = data["tools"].take();
            data["tools"] = json!([{"type":"namespace","name":"molt","description":"Molt host proposals only","tools":functions}]);
        }
    } else if streaming && protocol != Protocol::Gemini {
        data["stream"] = true.into();
    }
    configure(&mut data, protocol, model);
    let bytes = serde_json::to_vec(&data).map_err(|_| INVALID)?;
    if bytes.len() > request.limits.max_input_bytes {
        return Err("API request exceeds the context limit.".into());
    }
    Ok((bytes, sent))
}
fn decode(protocol: Protocol, model: &Model, text: &str) -> Result<Completion, String> {
    if !text.trim_start().starts_with('{') || text.len() > 1_048_576 || text.contains('\u{fffd}') {
        return Err(INVALID.into());
    }
    // Check even ignored fields, then keep the typed decoders on the original text.
    unique::parse(text).map_err(|_| INVALID)?;
    match protocol {
        Protocol::Anthropic => messages::parse(model, text),
        Protocol::OpenAI => responses::parse(model, text),
        Protocol::Gemini => gemini::parse(model, text),
    }
}
/// Remember the request that produced a fresh call.
fn bind(reply: &mut Completion, sent: Option<Sent>) {
    if let Some(NativeCall::Api(call)) = &mut reply.native_call
        && let Some(call) = Arc::get_mut(call)
    {
        call.sent = sent;
    }
}

pub(super) fn ask(
    request: Request<'_>,
    stop: &AtomicBool,
    sink: Option<Sink>,
) -> Result<Completion, String> {
    let model = request.model;
    if !model.valid() || !model.authorized(request.consent) {
        return Err("API destination not confirmed.".into());
    }
    let protocol = match model.provider {
        Provider::OpenAI => Protocol::OpenAI,
        provider => provider.protocol().ok_or("No native API selected")?,
    };
    let (body, sent) = encode(protocol, model, &request, sink.is_some())?;
    let text = match model.provider {
        Provider::OpenAI => plan::send(body, stop, sink, request.limits)?,
        Provider::Direct(p) => hosted::send(p, &model.id, body, stop, sink, request.limits)?,
        Provider::Api(g) => transport::gateway(g, &model.id, body, stop, sink, request.limits)?,
        _ => return Err("No native API selected".into()),
    };
    let mut reply = decode(protocol, model, &text)?;
    bind(&mut reply, sent);
    if matches!(reply.intent, Intent::Shell { .. })
        && (request.review.is_some() || request.input.mode == Policy::ChatOnly.label())
    {
        return Err("Unexpected tool call in a tool-free request. Nothing ran.".into());
    }
    if let Some(NativeCall::Api(call)) = &reply.native_call
        && let Some(id) = call.id()
        && request.input.history.iter().any(|entry| {
            matches!(&entry.native_call, Some(NativeCall::Api(old))
                if old.model == *model && old.id() == Some(id))
        })
    {
        return Err("API repeated a tool call ID. No new command was approved.".into());
    }
    Ok(reply)
}
impl Replay {
    fn id(&self) -> Option<&str> {
        match &self.correlation {
            Correlation::Messages { id, .. } | Correlation::Responses { call_id: id, .. } => {
                Some(id)
            }
            Correlation::Gemini { id, .. } => id.as_deref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_levels_are_protocol_specific_and_auto_omits_overrides() {
        let mut seen = std::collections::HashSet::new();
        for p in Protocol::ALL {
            for profile in p.profiles() {
                assert!(seen.insert(profile.id));
                let mut model = p.direct(profile.id).unwrap();
                assert!(model.valid());
                let mut data = json!({});
                configure(&mut data, p, &model);
                assert_eq!(data, json!({}));
                for level in model.efforts() {
                    model.effort = level.to_string();
                    assert!(model.valid());
                    let mut data = json!({});
                    configure(&mut data, p, &model);
                    match (level, p) {
                        (&"auto", _) => assert_eq!(data, json!({})),
                        (&"none", Protocol::Anthropic) => {
                            assert_eq!(data["thinking"]["type"], "disabled")
                        }
                        (_, Protocol::Anthropic) => {
                            assert_eq!(data["output_config"]["effort"], *level)
                        }
                        (_, Protocol::OpenAI) => assert_eq!(data["reasoning"]["effort"], *level),
                        (_, Protocol::Gemini) if model.id.starts_with("gemini-2.5-") => assert!(
                            data["generationConfig"]["thinkingConfig"]["thinkingBudget"]
                                .is_number()
                        ),
                        (_, Protocol::Gemini) => assert_eq!(
                            data["generationConfig"]["thinkingConfig"]["thinkingLevel"],
                            level.to_ascii_uppercase()
                        ),
                    }
                }
                model.effort = "ultracode".into();
                assert!(!model.valid());
            }
            let mut custom = p.direct("custom").unwrap();
            assert!(custom.efforts().is_empty());
            custom.effort = "max".into();
            assert!(!custom.valid());
        }
        assert_eq!(seen.len(), 50);
    }
    #[test]
    fn cache_and_reasoning_are_subsets_not_extra_tokens() {
        let openai = json!({"status":"completed","output":[{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"ok"}]}],"usage":{"input_tokens":10,"input_tokens_details":{"cached_tokens":4},"output_tokens":8,"output_tokens_details":{"reasoning_tokens":5}}});
        let gemini = json!({"candidates":[{"finishReason":"STOP","content":{"role":"model","parts":[{"text":"ok"}]}}],"usageMetadata":{"promptTokenCount":10,"cachedContentTokenCount":4,"thoughtsTokenCount":5,"totalTokenCount":18}});
        for (p, id, frame) in [
            (Protocol::OpenAI, "gpt-5.4", openai),
            (Protocol::Gemini, "gemini-2.5-flash", gemini),
        ] {
            let model = p.direct(id).unwrap();
            let reply = decode(p, &model, &frame.to_string()).unwrap();
            let u = &reply.usage;
            assert_eq!(
                (
                    u.input_tokens,
                    u.cache_read_input_tokens,
                    u.output_tokens,
                    u.reasoning_tokens
                ),
                (6, 4, 8, Some(5))
            );
            let mut s = crate::agent::Session::new(std::env::temp_dir());
            s.model = model;
            s.submit("hello".into(), Some(Consent::Direct(p)));
            s.receive(Ok(crate::agent::Reply::Model(reply)));
            assert_eq!(s.meter.tokens, 18);
            assert_eq!(s.meter.details.reasoning, 5);
            assert_eq!(s.meter.list_usd, None);
            assert!(
                (s.meter.details.estimated_usd
                    - if p == Protocol::OpenAI {
                        0.000136
                    } else {
                        0.00002192
                    })
                .abs()
                    < 1e-10
            );
            let saved = serde_json::to_string(&s).unwrap();
            let restored: crate::agent::Session = serde_json::from_str(&saved).unwrap();
            assert_eq!(restored.meter.details.read, 4);
        }
        assert!(Usage::inclusive(10, 5, 11, None).is_err());
        assert!(Usage::inclusive(10, 5, 0, Some(6)).is_err());
    }
    #[test]
    fn thinking_signatures_are_replayed_but_not_exposed_to_the_transcript() {
        let p = Protocol::Anthropic;
        let m = p.direct("claude-sonnet-5-5").unwrap();
        let frame = json!({"type":"message","role":"assistant","stop_reason":"tool_use","content":[{"type":"thinking","thinking":"internal reasoning","signature":"private-signature"},{"type":"tool_use","id":"call-id","name":"shell","input":{"command":"pwd","timeout_s":3}}],"usage":{"input_tokens":10,"cache_read_input_tokens":5,"cache_creation_input_tokens":4,"output_tokens":2}});
        let reply = decode(p, &m, &frame.to_string()).unwrap();
        assert_eq!(reply.usage.context(), 19);
        assert!((m.estimate(&reply.usage).unwrap() - 0.0000505).abs() < 1e-10);
        let mut s = crate::agent::Session::new(std::env::temp_dir());
        s.model = m.clone();
        let job = s.submit("hello".into(), Some(Consent::Direct(p)));
        let reply = job.run_with(&AtomicBool::new(false), |req, _| {
            let mut reply = reply;
            bind(&mut reply, encode(p, &m, &req, false)?.1);
            Ok(reply)
        });
        s.receive(reply);
        s.approve(1).unwrap();
        let job = s
            .receive(Ok(crate::agent::Reply::Output("fixture".into())))
            .unwrap();
        let saved = serde_json::to_string(&s).unwrap();
        assert!(!saved.contains("private-signature") && !saved.contains("internal reasoning"));
        job.run_with(&AtomicBool::new(false), |req, _| {
            let data: Value = serde_json::from_slice(&encode(p, &m, &req, false)?.0).unwrap();
            assert_eq!(
                data["messages"][2]["content"][0]["signature"],
                "private-signature"
            );
            assert_eq!(data["messages"][3]["content"][0]["tool_use_id"], "call-id");
            Completion::answer("ok".into())
        })
        .unwrap();
    }
    #[test]
    fn tiered_rates_do_not_apply_to_unpriced_or_subscription_models() {
        let u = Usage {
            input_tokens: 300_000,
            ..Default::default()
        };
        let p = Protocol::OpenAI;
        assert_eq!(p.direct("gpt-5.4").unwrap().estimate(&u), Some(1.5));
        assert_eq!(p.direct("not-catalogued").unwrap().estimate(&u), None);
        assert_eq!(Model::new(Provider::OpenAI).estimate(&u), None);
    }
}
