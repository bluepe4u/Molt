//! Plan streams can finish items individually without repeating them in the
//! terminal frame. Never assemble a message or arguments from preview deltas.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct PlanEvents {
    items: BTreeMap<u64, Value>,
    added: BTreeMap<u64, String>,
    count: usize,
    stage: &'static str,
}

impl PlanEvents {
    pub(super) fn begin(&mut self) {
        self.count += 1;
        self.stage = "event framing or JSON";
    }
    pub(super) fn diagnostic(&self) -> String {
        if self.count == 0 {
            "before first event".into()
        } else {
            format!("event {}: {}", self.count, self.stage)
        }
    }
    // Return true for out-of-band metadata. These events have their own
    // sequencing and can also arrive just after response.completed.
    pub(super) fn prepare(&mut self, event: &mut Value, terminal: bool) -> Result<bool, String> {
        let kind = event["type"].as_str().ok_or(INVALID)?;
        if matches!(
            kind,
            "keepalive" | "response.metadata" | "codex.response.metadata"
        ) {
            return Ok(true);
        }
        if terminal {
            self.stage = "unexpected event after response.completed";
            return Err(INVALID.into());
        }
        // Never include raw event names, IDs, payloads or errors in notices.
        self.stage = match kind {
            "response.created" | "response.queued" | "response.in_progress" => "response start",
            "response.output_item.added" => "output item added",
            "response.output_item.done" => "output item done",
            "response.output_text.delta" | "response.output_text.done" => "output text",
            "response.content_part.added" | "response.content_part.done" => "content part",
            "response.function_call_arguments.delta" | "response.function_call_arguments.done" => {
                "function arguments"
            }
            "response.completed" => "response.completed",
            "response.failed" | "response.incomplete" | "error" => "provider failure",
            _ if kind.starts_with("response.reasoning") => "reasoning",
            _ => "unsupported event type",
        };
        match kind {
            "response.output_item.added" => {
                if let Some(index) = event.get("output_index") {
                    let index = index.as_u64().ok_or(INVALID)?;
                    let id = event["item"]["id"].as_str().unwrap_or_default();
                    if self.added.insert(index, id.to_owned()).is_some()
                        || self.items.contains_key(&index)
                    {
                        return Err(INVALID.into());
                    }
                }
            }
            "response.output_item.done" => {
                let index = match event.get("output_index") {
                    Some(i) => i.as_u64().ok_or(INVALID)?,
                    None => self.items.len() as u64,
                };
                let item = &event["item"];
                if self
                    .added
                    .remove(&index)
                    .is_some_and(|id| !id.is_empty() && item["id"] != id)
                    || self.items.insert(index, item.clone()).is_some()
                {
                    return Err(INVALID.into());
                }
            }
            "response.completed" => self.complete(&mut event["response"])?,
            _ => (),
        }
        Ok(false)
    }

    fn complete(&mut self, response: &mut Value) -> Result<(), String> {
        if !response.is_object()
            || !response["error"].is_null()
            || !response["incomplete_details"].is_null()
            || response.get("status").is_some_and(|s| s != "completed")
        {
            return Err(INVALID.into());
        }
        let output = response.get("output");
        if let Some(items) = output.and_then(Value::as_array).filter(|a| !a.is_empty()) {
            // The full output is authoritative. Don't accept a different call
            // from the one that the server already marked done.
            for (index, item) in &self.items {
                if item["type"] == "function_call" {
                    let final_item = items
                        .get(usize::try_from(*index).map_err(|_| INVALID)?)
                        .ok_or(INVALID)?;
                    for field in ["type", "call_id", "namespace", "name", "arguments"] {
                        if final_item[field] != item[field] {
                            return Err(INVALID.into());
                        }
                    }
                }
            }
            return Ok(());
        }
        self.stage = "response.completed without a complete set of output items";
        if output.is_some_and(|o| !o.is_array())
            || self.items.is_empty()
            || !self.added.is_empty()
            || response["id"].as_str().is_none_or(str::is_empty)
            || !self.items.keys().copied().eq(0..self.items.len() as u64)
        {
            return Err(INVALID.into());
        }
        let mut items: Vec<_> = std::mem::take(&mut self.items).into_values().collect();
        for item in &mut items {
            if item["type"] == "message" && item.get("status").is_none() {
                // Only an output_item.done message has this implicit status.
                item["status"] = "completed".into();
            }
        }
        self.stage = "compact response.completed";
        response["output"] = Value::Array(items);
        response["status"] = "completed".into();
        Ok(())
    }
}
