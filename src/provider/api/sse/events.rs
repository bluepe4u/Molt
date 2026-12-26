use super::*;

type Event = Result<Option<Value>, String>;
pub(super) enum Parser {
    Messages(Messages),
    Responses(Responses),
    Gemini(Gemini),
}
impl Parser {
    pub(super) fn new(p: Protocol) -> Self {
        match p {
            Protocol::Anthropic => Self::Messages(Messages::default()),
            Protocol::OpenAI => Self::Responses(Responses::default()),
            Protocol::Gemini => Self::Gemini(Gemini::default()),
        }
    }
    pub(super) fn accept(&mut self, v: Value, preview: &mut Preview<'_>) -> Event {
        match self {
            Self::Messages(m) => m.event(v, preview),
            Self::Responses(r) => r.event(v, preview),
            Self::Gemini(g) => g.event(v, preview),
        }
    }
}

#[derive(Default)]
pub(super) struct Messages {
    message: Value,
    content: Vec<Value>,
    block: Option<Value>,
    fragments: String,
    signature: String,
    cut: bool,
    stopped: bool,
}
impl Messages {
    fn event(&mut self, mut v: Value, out: &mut Preview<'_>) -> Event {
        let index = v["index"].as_u64() == Some(self.content.len() as u64);
        match v["type"].as_str().ok_or(INVALID)? {
            "ping" => (),
            "message_start" if self.message.is_null() => {
                let m = v["message"].take();
                if m["type"] != "message"
                    || m["role"] != "assistant"
                    || m["content"] != json!([])
                    || !m["usage"].is_object()
                    || !m["stop_reason"].is_null()
                    || !m["error"].is_null()
                {
                    return Err(INVALID.into());
                }
                self.message = m;
            }
            "message_stop" if self.stopped => {
                self.message["content"] = Value::Array(std::mem::take(&mut self.content));
                return Ok(Some(self.message.take()));
            }
            _ if self.message.is_null() || self.stopped => return Err(INVALID.into()),
            "content_block_start" if index && self.block.is_none() => {
                let block = v["content_block"].take();
                match block["type"].as_str() {
                    Some("text") if block["text"] == "" => {
                        if self.content.last().is_some_and(|b| b["type"] == "text") {
                            out.text("\n")?;
                        }
                    }
                    Some("tool_use") if block["input"] == json!({}) => (),
                    Some("thinking") if block["thinking"] == "" => (),
                    Some("redacted_thinking") => (),
                    _ => return Err(INVALID.into()),
                }
                self.block = Some(block);
            }
            "content_block_delta" if index => {
                let block = self.block.as_ref().ok_or(INVALID)?;
                let d = &v["delta"];
                let field = match (block["type"].as_str(), d["type"].as_str()) {
                    (Some("text"), Some("text_delta")) => "text",
                    (Some("thinking"), Some("thinking_delta")) if self.signature.is_empty() => {
                        "thinking"
                    }
                    (Some("thinking"), Some("signature_delta")) => "signature",
                    (Some("tool_use"), Some("input_json_delta")) => "partial_json",
                    _ => return Err(INVALID.into()),
                };
                let part = d[field].as_str().ok_or(INVALID)?;
                if field == "text" {
                    out.text(part)?;
                }
                if field == "signature" {
                    self.signature.push_str(part);
                } else {
                    self.fragments.push_str(part);
                }
            }
            "content_block_stop" if index => {
                let mut b = self.block.take().ok_or(INVALID)?;
                let data = std::mem::take(&mut self.fragments);
                match b["type"].as_str() {
                    Some("text") => b["text"] = data.into(),
                    Some("thinking") => {
                        b["thinking"] = data.into();
                        b["signature"] = std::mem::take(&mut self.signature).into();
                    }
                    // Only an output limit may leave a partial call. Checked below.
                    Some("tool_use") => match unique::parse(&data) {
                        Ok(input) => b["input"] = input,
                        Err(_) => self.cut = true,
                    },
                    _ => (),
                }
                self.content.push(b);
            }
            "message_delta" if self.block.is_none() && !self.content.is_empty() => {
                self.message["stop_reason"] =
                    v["delta"].get_mut("stop_reason").ok_or(INVALID)?.take();
                if self.cut && self.message["stop_reason"] != "max_tokens" {
                    return Err(INVALID.into());
                }
                let counts = v["usage"].as_object().ok_or(INVALID)?;
                if !v["usage"]["output_tokens"].is_u64() {
                    return Err(INVALID.into());
                }
                self.message["usage"]
                    .as_object_mut()
                    .ok_or(INVALID)?
                    .extend(counts.clone());
                self.stopped = true;
            }
            _ => return Err(INVALID.into()),
        }
        Ok(None)
    }
}

#[derive(Default)]
pub(super) struct Responses {
    id: Option<String>,
    sequence: Option<u64>,
    text: bool,
    tool: bool,
    commentary: bool,
}
impl Responses {
    fn event(&mut self, mut v: Value, out: &mut Preview<'_>) -> Event {
        // A terminal frame cannot undo an earlier refusal, even if its output
        // omits the message and contains a well-formed shell call instead.
        let refused = |part: &Value| part["type"] == "refusal" || !part["refusal"].is_null();
        if !v["response"]["refusal"].is_null()
            || refused(&v["part"])
            || refused(&v["item"])
            || v["item"]["content"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(refused))
        {
            return Err(INVALID.into());
        }
        // Sent during long reasoning. It carries no content and counts separately.
        if v["type"] == "keepalive" {
            return Ok(None);
        }
        if let Some(n) = v.get("sequence_number") {
            let n = n.as_u64().ok_or(INVALID)?;
            if self.sequence.is_some_and(|last| last >= n) {
                return Err(INVALID.into());
            }
            self.sequence = Some(n);
        }
        match v["type"].as_str().ok_or(INVALID)? {
            "response.created" if self.id.is_none() => {
                self.id = Some(v["response"]["id"].as_str().ok_or(INVALID)?.to_owned());
            }
            "response.output_text.delta" => {
                if !self.commentary {
                    self.text = true;
                    out.text(v["delta"].as_str().ok_or(INVALID)?)?;
                }
            }
            "response.output_item.added" | "response.output_item.done" => {
                match v["item"]["type"].as_str() {
                    Some("function_call") => self.tool = true,
                    Some("message") if v["item"]["phase"] == "commentary" => {
                        if self.text || self.tool {
                            return Err(INVALID.into());
                        }
                        self.commentary = v["type"] == "response.output_item.added";
                        if !self.commentary {
                            let parts = v["item"]["content"].as_array().ok_or(INVALID)?;
                            let text = parts
                                .iter()
                                .filter(|part| part["type"] == "output_text")
                                .filter_map(|part| part["text"].as_str())
                                .collect::<Vec<_>>()
                                .join("\n");
                            if out.key.is_some_and(|k| text.contains(k)) {
                                return Err(INVALID.into());
                            }
                            (out.emit)(Delta::Progress(&text));
                        }
                    }
                    Some("message") if !self.commentary => self.text = true,
                    Some("reasoning") => (),
                    _ => return Err(INVALID.into()),
                }
            }
            "response.function_call_arguments.delta" | "response.function_call_arguments.done" => {
                self.tool = true
            }
            "response.in_progress"
            | "response.queued"
            | "response.content_part.added"
            | "response.content_part.done"
            | "response.output_text.done"
            | "response.output_text.annotation.added"
            | "response.reasoning_summary_part.added"
            | "response.reasoning_summary_part.done"
            | "response.reasoning_summary_text.delta"
            | "response.reasoning_summary_text.done"
            | "response.reasoning_text.delta"
            | "response.reasoning_text.done" => (),
            "response.failed" => {
                // Only fixed diagnostics cross into the transcript, never a
                // provider-supplied code, message, parameter or request ID.
                let hint = match v["response"]["error"]["code"].as_str() {
                    Some("subscription_sharing_usage_limit_exceeded" | "rate_limit_exceeded") => {
                        "response.failed: check plan usage limits and credits"
                    }
                    Some("subscription_sharing_usage_unavailable") => {
                        "response.failed: could not check plan usage"
                    }
                    Some(
                        "subscription_sharing_user_not_eligible"
                        | "chatpass_v2_scope_not_authorized",
                    ) => "response.failed: check account and workspace permissions",
                    Some("subscription_sharing_unsupported_capability") => {
                        "response.failed: unsupported model capability"
                    }
                    _ => "response.failed",
                };
                return Err(hint.into());
            }
            "response.incomplete" => return Err("response.incomplete".into()),
            "response.completed" => {
                let r = v["response"].take();
                if self.id.as_deref().is_some_and(|id| r["id"] != id) {
                    return Err(INVALID.into());
                }
                let last = r["output"]
                    .as_array()
                    .and_then(|items| items.last())
                    .ok_or(INVALID)?;
                // Text may come before a call, so a call decides the last item.
                let end = if self.tool {
                    "function_call"
                } else {
                    "message"
                };
                if self.commentary || ((self.text || self.tool) && last["type"] != end) {
                    return Err(INVALID.into());
                }
                // The completed response already contains the exact arguments
                // and usage. Never concatenate argument deltas into a proposal.
                return Ok(Some(r));
            }
            _ => return Err(INVALID.into()),
        }
        Ok(None)
    }
}

#[derive(Default)]
pub(super) struct Gemini {
    text: String,
    call: Option<Value>,
    id: Option<String>,
}
impl Gemini {
    fn event(&mut self, mut v: Value, out: &mut Preview<'_>) -> Event {
        // Only the final event reaches the full reply decoder.
        for metadata in [&v["promptFeedback"], &v["usageMetadata"]] {
            if !metadata.is_null() && !metadata.is_object() {
                return Err(INVALID.into());
            }
        }
        if !v["promptFeedback"]["blockReason"].is_null() || v.get("type").is_some() {
            return Err(INVALID.into());
        }
        if let Some(id) = v.get("responseId") {
            let id = id.as_str().ok_or(INVALID)?;
            if self.id.get_or_insert_with(|| id.to_owned()) != id {
                return Err(INVALID.into());
            }
        }
        let [c] = v["candidates"]
            .as_array_mut()
            .ok_or(INVALID)?
            .as_mut_slice()
        else {
            return Err(INVALID.into());
        };
        if c.get("index").is_some_and(|i| i != 0) || c["content"]["role"] != "model" {
            return Err(INVALID.into());
        }
        if let Some(parts) = c["content"].get("parts") {
            for part in parts.as_array().ok_or(INVALID)? {
                if !part.is_object()
                    || part.get("thought").is_some_and(|x| !x.is_boolean())
                    || part.as_object().unwrap().keys().any(|k| {
                        !matches!(
                            k.as_str(),
                            "text" | "thought" | "thoughtSignature" | "functionCall"
                        )
                    })
                {
                    return Err(INVALID.into());
                }
                if part.get("functionCall").is_some() {
                    if self.call.is_some() || part.get("text").is_some() || part["thought"] == true
                    {
                        return Err(INVALID.into());
                    }
                    self.call = Some(part.clone());
                } else if part["thought"] != true {
                    if self.call.is_some() {
                        return Err(INVALID.into());
                    }
                    let text = part["text"].as_str().ok_or(INVALID)?;
                    self.text.push_str(text);
                    out.text(text)?;
                }
            }
        }
        match c.get("finishReason") {
            None => Ok(None),
            Some(reason) if reason == "STOP" => {
                let part = self
                    .call
                    .take()
                    .unwrap_or_else(|| json!({"text":self.text}));
                c["content"]["parts"] = Value::Array(vec![part]);
                Ok(Some(v))
            }
            _ => Err(INVALID.into()),
        }
    }
}
