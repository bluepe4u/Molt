//! SSE is transport, not authority. Reassemble one ordinary provider frame and
//! submit it to the same strict decoder as a non-streaming call, only after EOF.
use super::*;
mod events;
mod plan;

const MAX: usize = 1_048_576;
struct Preview<'a> {
    emit: Sink,
    key: Option<&'a str>,
    pending: String,
}
impl Preview<'_> {
    fn text(&mut self, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        let Some(key) = self.key else {
            (self.emit)(Delta::Text(text));
            return Ok(());
        };
        // Withhold any suffix that could become a reflected credential in the
        // next delta. Unlike fixed-size lookbehind, normal text is immediate.
        self.pending.push_str(text);
        if self.pending.contains(key) {
            return Err(INVALID.into());
        }
        let start = self.pending.len().saturating_sub(key.len() - 1);
        let end = self
            .pending
            .char_indices()
            .skip_while(|(i, _)| *i < start)
            .find(|(i, c)| *c == key.as_bytes()[0] as char && key.starts_with(&self.pending[*i..]))
            .map_or(self.pending.len(), |(i, _)| i);
        if end > 0 {
            (self.emit)(Delta::Text(&self.pending[..end]));
            self.pending.drain(..end);
        }
        Ok(())
    }
}

pub(super) struct Stream<'a> {
    parser: events::Parser,
    plan: Option<plan::PlanEvents>,
    preview: Preview<'a>,
    wire: usize,
    line: Vec<u8>,
    cr: bool,
    name: Option<String>,
    data: String,
    terminal: Option<Value>,
    done: bool,
}
impl<'a> Stream<'a> {
    pub(super) fn new(protocol: Protocol, emit: Sink, key: Option<&'a str>) -> Self {
        Self {
            parser: events::Parser::new(protocol),
            plan: None,
            preview: Preview {
                emit,
                key,
                pending: String::new(),
            },
            wire: 0,
            line: vec![],
            cr: false,
            name: None,
            data: String::new(),
            terminal: None,
            done: false,
        }
    }
    pub(super) fn plan(emit: Sink, key: Option<&'a str>) -> Self {
        Self {
            plan: Some(plan::PlanEvents::default()),
            ..Self::new(Protocol::OpenAI, emit, key)
        }
    }
    pub(super) fn diagnostic(&self) -> String {
        self.plan
            .as_ref()
            .map_or_else(|| INVALID.into(), plan::PlanEvents::diagnostic)
    }
    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<(), String> {
        // SSE repeats metadata (and, for Responses, often the entire answer).
        if bytes.len() > 8 * MAX - self.wire {
            return Err(INVALID.into());
        }
        self.wire += bytes.len();
        for &b in bytes {
            let cr = std::mem::replace(&mut self.cr, b == b'\r');
            match b {
                b'\n' if cr => continue,
                b'\r' | b'\n' => self.line()?,
                _ if self.line.len() < MAX => self.line.push(b),
                _ => return Err(INVALID.into()),
            }
        }
        Ok(())
    }
    fn line(&mut self) -> Result<(), String> {
        if self.line.is_empty() {
            return self.dispatch();
        }
        let line = std::str::from_utf8(&self.line).map_err(|_| INVALID)?;
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "data" if self.data.len() + value.len() < MAX => {
                self.data.push_str(value);
                self.data.push('\n');
            }
            "event" if self.name.is_none() => self.name = Some(value.into()),
            "" | "id" | "retry" => (),
            _ => return Err(INVALID.into()),
        }
        self.line.clear();
        Ok(())
    }
    fn dispatch(&mut self) -> Result<(), String> {
        if self.data.is_empty() && self.name.is_none() {
            return Ok(());
        }
        if let Some(plan) = &mut self.plan {
            plan.begin();
        }
        self.data.pop();
        if self.data == "[DONE]"
            && !self.done
            && (self.name.is_none()
                || (self.plan.is_some()
                    && matches!(self.name.as_deref(), Some("done" | "message"))))
            && self.terminal.is_some()
            && matches!(self.parser, events::Parser::Responses(_))
        {
            self.done = true;
        } else {
            if self.done
                || self.data.contains('\u{fffd}')
                || self.preview.key.is_some_and(|k| self.data.contains(k))
            {
                return Err(INVALID.into());
            }
            let mut event = unique::parse(&self.data).map_err(|_| INVALID)?;
            if !event.is_object()
                || !event["error"].is_null()
                || self
                    .name
                    .as_ref()
                    .is_some_and(|name| name != "message" && event["type"].as_str() != Some(name))
            {
                return Err(INVALID.into());
            }
            let metadata = if let Some(plan) = &mut self.plan {
                plan.prepare(&mut event, self.terminal.is_some())?
            } else {
                false
            };
            if !metadata {
                if self.terminal.is_some() {
                    return Err(INVALID.into());
                }
                self.terminal = self.parser.accept(event, &mut self.preview)?;
            }
        }
        self.data.clear();
        self.name = None;
        Ok(())
    }
    pub(super) fn finish(self) -> Result<String, String> {
        if !self.line.is_empty() || self.name.is_some() || !self.data.is_empty() {
            return Err(INVALID.into());
        }
        let text = self.terminal.ok_or(INVALID)?.to_string();
        if text.len() > MAX {
            return Err(INVALID.into());
        }
        // An incomplete key prefix need not appear in a transient preview.
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    fn observe() -> (Sink, mpsc::Receiver<String>) {
        let (tx, rx) = mpsc::channel();
        (
            Arc::new(move |delta| {
                let Delta::Text(s) = delta else {
                    panic!("only visible text")
                };
                tx.send(s.to_owned()).unwrap();
            }),
            rx,
        )
    }
    #[test]
    fn fragments_utf8_multiline_data_and_trailing_done() {
        let (sink, rx) = observe();
        let mut stream = Stream::new(Protocol::OpenAI, sink, None);
        let events = concat!(
            ": heartbeat\r\n\r\nevent: response.output_text.delta\r\ndata: {\"type\":\"response.output_text.delta\",\r\ndata: \"delta\":\"hi 🦀\"}\r\n\r\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"output\":[{\"type\":\"message\"}]}}\n\ndata: [DONE]\n\n"
        );
        for byte in events.as_bytes() {
            stream.push(&[*byte]).unwrap();
        }
        assert_eq!(rx.try_recv().unwrap(), "hi 🦀");
        assert!(stream.finish().is_ok());
    }
    #[test]
    fn split_or_escaped_key_is_not_emitted() {
        let (sink, rx) = observe();
        let mut stream = Stream::new(Protocol::OpenAI, sink, Some("sk-fixture-only"));
        stream
            .push(b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"safe sk-fixt\"}\n\n")
            .unwrap();
        assert_eq!(rx.try_recv().unwrap(), "safe ");
        assert!(stream.push(b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"\\u0075re-only\"}\n\n").is_err());
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn ambiguous_keys_wrong_event_invalid_bytes_and_overflow_fail_closed() {
        for data in [
            "data: {\"type\":\"error\",\"type\":\"response.queued\"}\n\n",
            "event: error\ndata: {\"type\":\"response.queued\"}\n\n",
            "data: [DONE]\n\n",
            "data: {\"type\":\"response.failed\"}\n\n",
        ] {
            let mut stream = Stream::new(Protocol::OpenAI, observe().0, None);
            assert!(stream.push(data.as_bytes()).is_err());
        }
        assert!(unique::parse(r#"{"args":{"command":"a","\u0063ommand":"b"}}"#).is_err());
        let mut stream = Stream::new(Protocol::OpenAI, observe().0, None);
        assert!(stream.push(b"data: \xff\n\n").is_err());
        let mut stream = Stream::new(Protocol::Gemini, observe().0, None);
        assert!(stream.push(&vec![b'x'; MAX + 1]).is_err());
    }
}
