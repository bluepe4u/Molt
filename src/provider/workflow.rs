//! Claude's Workflow is an isolated orchestrator. Only its final parent answer enters Molt.
use super::*;
use std::collections::BTreeSet;

const UPDATE: &str =
    "Ultracode requires Claude Code 2.1.284 or later. Update Claude Code or turn off Ultracode.";
const INVALID: &str =
    "Claude returned a failed, incomplete or unexpected workflow. No shell command was approved.";

fn supported(version: &str) -> bool {
    let Some(first) = version.split_whitespace().next() else {
        return false;
    };
    let mut parts = first.split('.').map(str::parse::<u32>);
    matches!((parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(Ok(a)), Some(Ok(b)), Some(Ok(c)), None) if (a,b,c) >= (2,1,284))
}
pub(super) fn check_version(cli: &Path, stop: &AtomicBool) -> Result<(), String> {
    let mut cmd = Command::new(cli);
    cmd.arg("--version");
    let out = capture(cmd, None, 1024, Duration::from_secs(8), stop).map_err(|_| UPDATE)?;
    if !out.status.success() || !supported(&out.stdout) {
        return Err(UPDATE.into());
    }
    Ok(())
}

// In print mode a workflow produces a normal result *and* a subsequent result
// for its task notification. Correlate run IDs; never pick an arbitrary last line.
pub(super) fn parse(text: &str) -> Result<Completion, String> {
    if text.contains('\u{fffd}') {
        return Err(INVALID.into());
    }
    let mut initialized = false;
    let mut requested = BTreeSet::new();
    let mut running = BTreeSet::new();
    let mut completed = BTreeSet::new();
    let mut answer = None;
    let mut limits = Vec::new();
    for line in text.lines() {
        let event: Value = serde_json::from_str(line).map_err(|_| INVALID)?;
        match event["type"].as_str().ok_or(INVALID)? {
            "system" if answer.is_none() => match event["subtype"].as_str() {
                Some("init") => {
                    if event["tools"] != json!(["Workflow"]) || event["mcp_servers"] != json!([]) {
                        return Err("Workflow is unavailable or unexpected tools are enabled. Check Claude Code policy and version.".into());
                    }
                    initialized = true;
                }
                Some("task_started") => {
                    let run = event["run_id"].as_str().ok_or(INVALID)?;
                    if !initialized
                        || event["task_type"] != "local_workflow"
                        || !requested.remove(event["tool_use_id"].as_str().ok_or(INVALID)?)
                        || run.is_empty()
                        || !running.insert(run.to_owned())
                    {
                        return Err(INVALID.into());
                    }
                }
                Some("task_notification") => {
                    let run = event["run_id"].as_str().ok_or(INVALID)?;
                    if event["status"] != "completed"
                        || !running.remove(run)
                        || !completed.insert(run.to_owned())
                    {
                        return Err(INVALID.into());
                    }
                }
                _ => (),
            },
            "user" | "assistant" | "stream_event" if answer.is_none() => {
                if let Some(parts) = event["message"]["content"].as_array() {
                    for part in parts {
                        if part["is_error"] == true
                            || (part["type"] == "tool_use"
                                && (part["name"] != "Workflow"
                                    || !requested
                                        .insert(part["id"].as_str().ok_or(INVALID)?.to_owned())))
                        {
                            return Err(INVALID.into());
                        }
                    }
                }
            }
            "rate_limit_event" => {
                if let Ok(mut info) =
                    serde_json::from_value::<Limit>(event["rate_limit_info"].clone())
                {
                    info.observed_at = crate::now();
                    limits.push(info);
                }
            }
            "result" if initialized && requested.is_empty() && running.is_empty() => {
                if event["permission_denials"]
                    .as_array()
                    .is_some_and(|d| !d.is_empty())
                {
                    return Err(INVALID.into());
                }
                if answer.is_some() {
                    let origin = &event["origin"];
                    if origin["kind"] != "task-notification"
                        || !completed.remove(origin["runId"].as_str().ok_or(INVALID)?)
                    {
                        return Err(INVALID.into());
                    }
                } else if !event["origin"].is_null() {
                    return Err(INVALID.into());
                }
                // Validate every frame, including intermediate answers. Claude reports
                // cumulative cost/modelUsage but per-result usage in this mode.
                let mut reply = Completion::parse(line)?;
                if let Some(models) = event["modelUsage"].as_object().filter(|v| !v.is_empty()) {
                    let sum = |key: &str| {
                        models.values().fold(0u64, |n, m| {
                            n.saturating_add(m[key].as_u64().unwrap_or_default())
                        })
                    };
                    reply.usage = Usage {
                        input_tokens: sum("inputTokens"),
                        output_tokens: sum("outputTokens"),
                        cache_creation_input_tokens: sum("cacheCreationInputTokens"),
                        cache_read_input_tokens: sum("cacheReadInputTokens"),
                    };
                }
                answer = Some(reply);
            }
            _ => return Err(INVALID.into()),
        }
    }
    if !completed.is_empty() || !running.is_empty() {
        return Err(INVALID.into());
    }
    let mut reply = answer.ok_or(INVALID)?;
    reply.limits = limits;
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    const FRAME: &str = include_str!("../../tests/workflow.jsonl");

    #[test]
    fn workflow_requires_independent_effort_support() {
        for v in ["2.1.284 (Claude Code)", "2.1.332", "2.2.1", "3.0.0"] {
            assert!(supported(v));
        }
        for v in ["2.1.283", "1.9.800", "2.1.284-preview", "", "unknown"] {
            assert!(!supported(v));
        }
        let mut m = Model {
            ultracode: true,
            ..Default::default()
        };
        for effort in m.efforts() {
            m.effort = effort.to_string();
            assert!(m.valid());
            assert!(!m.authorized(None));
            assert!(m.authorized(Some(Consent::Workflows(None))));
            let fable = m.with_id("claude-fable-5-2");
            assert!(!fable.authorized(Some(Consent::Workflows(None))));
            assert!(!fable.authorized(Some(Consent::Fable(Tier::Pro))));
            assert!(fable.authorized(Some(Consent::Workflows(Some(Tier::Pro)))));
        }
    }
    #[test]
    fn only_completed_correlated_workflows_produce_an_answer() {
        let reply = parse(FRAME).unwrap();
        assert_eq!(reply.result, "final answer");
        assert_eq!(reply.usage.input_tokens, 40);
        assert!(Completion::parse(FRAME).is_err());
        for bad in [
            FRAME.lines().take(7).collect::<Vec<_>>().join("\n"),
            FRAME.replace("completed", "failed"),
            FRAME.replace("completed", "cancelled"),
            FRAME.replace("task_notification", "task_progress"),
            FRAME.replace("task_started", "task_progress"),
            FRAME.replace("[\"Workflow\"]", "[\"Bash\"]"),
            FRAME.replace("\"name\":\"Workflow\"", "\"name\":\"Read\""),
            FRAME.replace("\"runId\":\"run1\"", "\"runId\":\"other\""),
            FRAME.replacen("end_turn", "max_tokens", 1),
            format!("{FRAME}{FRAME}"),
            format!("{FRAME}{{"),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
    }
}
