//! On-demand, read-only account probes. No inference, persisted identity or billing authority.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Claude,
    Codex,
}

#[derive(Debug, Default)]
pub struct Report {
    pub plan: &'static str,
    pub windows: Vec<Limit>,
    pub credits: Option<String>,
    pub reset_credits: Option<u64>,
    pub included_allowed: Option<bool>,
}

pub type Status = Result<Report, &'static str>;
const FAILED: &str = "Couldn’t verify account. Check the CLI and try again.";

pub fn refresh(service: Service, stop: &AtomicBool) -> Status {
    let root = tempfile::tempdir().map_err(|_| FAILED)?;
    match service {
        Service::Claude => {
            let cli = executable("claude").map_err(|_| "Install Claude Code first.")?;
            if fable::overridden() {
                return Err("API or gateway override detected. Subscription use is ambiguous.");
            }
            let out = fable::auth(&cli, root.path(), stop).ok_or(FAILED)?;
            claude(&out.stdout, out.status.success())
        }
        Service::Codex => {
            let cli = executable("codex").map_err(|_| "Install the Codex CLI first.")?;
            let child = || codex::child(&cli, root.path());
            match codex::status(child(), stop) {
                CodexStatus::Connected => (),
                CodexStatus::SignedOut => {
                    return Err("Signed out. Connect ChatGPT in Settings → Models.");
                }
                CodexStatus::OtherLogin => return Err("Switch to a ChatGPT login in Codex first."),
                _ => return Err(FAILED),
            }
            let mut cmd = child();
            cmd.args([
                "app-server",
                "--stdio",
                "-c",
                codex::LOGIN_STORE,
                "-c",
                "model_provider=\"openai\"",
                "-c",
                "chatgpt_base_url=\"https://chatgpt.com/backend-api\"",
                "--disable",
                "hooks",
                "--disable",
                "plugins",
            ]);
            crate::process::exchange(cmd, Duration::from_secs(15), stop, |input, output| {
                query(input, output)
            })
            .ok_or("Couldn’t verify ChatGPT limits. Update Codex or check /status.")
        }
    }
}

fn claude(text: &str, success: bool) -> Status {
    let data: Value = serde_json::from_str(text).map_err(|_| FAILED)?;
    if data["loggedIn"] == false {
        return Err("Signed out. Run claude auth login.");
    }
    if !success || data["loggedIn"] != true {
        return Err(FAILED);
    }
    if data["authMethod"] != "claude.ai"
        || (!data["apiProvider"].is_null() && data["apiProvider"] != "firstParty")
    {
        return Err("Other login detected. Claude subscription not verified.");
    }
    let plan = match data["subscriptionType"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "pro" => "Pro",
        "max" => "Max",
        "team" => "Team",
        "enterprise" => "Enterprise",
        _ => "Tier unknown",
    };
    Ok(Report {
        plan,
        ..Default::default()
    })
}

// One stdio session, correlated replies. Ignore notifications, never respond to
// server requests. Bound the entire exchange, including unterminated lines.
fn query(mut input: impl Write, output: impl Read) -> Option<Report> {
    let mut lines = BufReader::new(output.take(256 * 1024)).lines();
    let mut call = |id: u32, method: &str, params: Value| -> Option<Value> {
        writeln!(
            input,
            "{}",
            json!({"id":id,"method":method,"params":params})
        )
        .ok()?;
        input.flush().ok()?;
        for line in lines.by_ref() {
            let frame: Value = serde_json::from_str(&line.ok()?).ok()?;
            if frame.get("id").is_none() && frame["method"].is_string() {
                continue;
            }
            if frame["id"] != id
                || frame.get("method").is_some()
                || frame.get("error").is_some()
                || !frame["result"].is_object()
            {
                return None;
            }
            if method == "initialize" {
                writeln!(input, "{}", json!({"method":"initialized"})).ok()?;
            }
            return Some(frame["result"].clone());
        }
        None
    };
    call(
        1,
        "initialize",
        json!({"clientInfo":{"name":"molt","version":env!("CARGO_PKG_VERSION")},"capabilities":null}),
    )?;
    let account = call(2, "account/read", json!({"refreshToken":false}))?;
    if account["account"]["type"] != "chatgpt"
        || ![&account["userId"], &account["account"]["email"]]
            .iter()
            .any(|id| id.as_str().is_some_and(|s| !s.trim().is_empty()))
    {
        return None;
    }
    let usage = call(
        3,
        "account/rateLimits/read",
        json!({"excludeResetCreditDetails":true}),
    )?;
    let after = call(4, "account/read", json!({"refreshToken":false}))?;
    if account != after {
        return None;
    }
    parse_usage(&usage, account["account"]["planType"].as_str()?)
}

fn parse_usage(usage: &Value, tier: &str) -> Option<Report> {
    let main = &usage["rateLimits"];
    if !main.is_object()
        || main["planType"]
            .as_str()
            .is_some_and(|p| p != tier && p != "unknown" && tier != "unknown")
    {
        return None;
    }
    let tier = if tier == "unknown" {
        main["planType"].as_str().unwrap_or(tier)
    } else {
        tier
    };
    let plan = match tier {
        "free" => "Free",
        "go" => "Go",
        "plus" => "Plus",
        "pro" => "Pro",
        "prolite" => "Pro Lite",
        "promax" => "Pro Max",
        "team" => "Team",
        "business" => "Business",
        "enterprise" => "Enterprise",
        "edu" => "Edu",
        _ => "Tier unknown",
    };
    let mut report = Report {
        plan,
        included_allowed: usage["ordinaryUsageAllowed"].as_bool(),
        credits: credits(&main["credits"]),
        reset_credits: usage["rateLimitResetCredits"]["availableCount"].as_u64(),
        ..Default::default()
    };
    let now = crate::now();
    let mut bucket = |name: &str, data: &Value| {
        for key in ["primary", "secondary"] {
            let item = &data[key];
            let Some(percent) = item["usedPercent"]
                .as_f64()
                .filter(|p| (0.0..=100.0).contains(p))
            else {
                continue;
            };
            let reset = item["resetsAt"].as_u64();
            if !item["resetsAt"].is_null() && reset.is_none() {
                continue;
            }
            let duration = match item["windowDurationMins"].as_u64() {
                Some(10080) => "Weekly".into(),
                Some(m) if m > 0 && m % 60 == 0 => format!("{}-hour", m / 60),
                Some(m) if m > 0 => format!("{m}-min"),
                _ if key == "primary" => "Primary".into(),
                _ => "Secondary".into(),
            };
            let label = if name == "codex" {
                duration
            } else {
                format!("{name} · {duration}")
            };
            report.windows.push(Limit {
                rate_limit_type: Some(label),
                status: String::new(),
                utilization: Some(percent / 100.),
                resets_at: reset,
                observed_at: now,
            });
        }
    };
    match usage["rateLimitsByLimitId"]
        .as_object()
        .filter(|m| !m.is_empty())
    {
        Some(map) => {
            for (name, data) in map.iter().take(24) {
                if data["planType"]
                    .as_str()
                    .is_some_and(|p| p != tier && p != "unknown" && tier != "unknown")
                {
                    return None;
                }
                if !name.is_empty()
                    && name.len() <= 48
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_- .".contains(&c))
                {
                    bucket(name, data);
                }
            }
        }
        None => bucket("codex", main),
    }
    Some(report)
}

fn credits(data: &Value) -> Option<String> {
    if data["unlimited"] == true {
        return Some("Unlimited".into());
    }
    if let Some(s) = data["balance"].as_str()
        && s.len() <= 24
        && s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && s.parse::<f64>().is_ok()
    {
        return Some(s.into());
    }
    data["hasCredits"]
        .as_bool()
        .map(|has| if has { "Available" } else { "None available" }.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_status_is_informational_and_redacted() {
        let mut data = json!({"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"max","email":"private"});
        let read = |data: &Value, success| claude(&data.to_string(), success);
        assert_eq!(read(&data, true).unwrap().plan, "Max");
        assert!(read(&data, false).is_err());
        data["subscriptionType"] = json!("private");
        assert_eq!(read(&data, true).unwrap().plan, "Tier unknown");
        data["authMethod"] = json!("api_key");
        assert!(read(&data, true).is_err());
        assert!(
            read(&json!({"loggedIn":false}), false)
                .unwrap_err()
                .contains("Signed out")
        );
        assert!(claude("private", true).is_err());
    }

    fn fixture() -> String {
        let account = json!({"account":{"type":"chatgpt","email":"private","planType":"plus"},"userId":"private"});
        let usage = json!({"ordinaryUsageAllowed":false,"rateLimits":{
            "planType":"plus","primary":{"usedPercent":98},"credits":{"hasCredits":true,"unlimited":false,"balance":"10.50"}},
            "rateLimitResetCredits":{"availableCount":2},
            "rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":25,"windowDurationMins":300},
            "secondary":{"usedPercent":99,"windowDurationMins":10080,"resetsAt":1}},
            "model-b":{"primary":{"usedPercent":0,"windowDurationMins":1440}}}});
        [
            json!({"id":1,"result":{}}),
            json!({"method":"notifications/test"}),
            json!({"id":2,"result":account}),
            json!({"id":3,"result":usage}),
            json!({"id":4,"result":account}),
        ]
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
    }

    #[test]
    fn correlated_reads_only_and_no_duplicate_legacy_bucket() {
        let mut requests = vec![];
        let report = query(&mut requests, fixture().as_bytes()).unwrap();
        let text = String::from_utf8(requests).unwrap();
        let frames: Vec<Value> = text
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(
            frames
                .iter()
                .map(|v| v["method"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "initialize",
                "initialized",
                "account/read",
                "account/rateLimits/read",
                "account/read"
            ]
        );
        assert_eq!(frames[2]["params"]["refreshToken"], false);
        assert!(!format!("{report:?}{text}").contains("private"));
        assert_eq!(report.plan, "Plus");
        assert_eq!(report.credits.as_deref(), Some("10.50"));
        assert_eq!(report.reset_credits, Some(2));
        assert_eq!(report.included_allowed, Some(false));
        assert_eq!(report.windows.len(), 3);
        assert_eq!(
            report.windows[0].recent_utilization(crate::now()),
            Some(0.25)
        );
        assert_eq!(report.windows[1].recent_utilization(crate::now()), None);
        assert_eq!(report.windows[2].utilization, Some(0.0));
    }

    #[test]
    fn ambiguous_invalid_and_unrelated_replies_never_supply_a_balance() {
        let good = fixture();
        for bad in [
            good.replacen("private", "other", 1),
            good.replace("\"id\":3", "\"id\":2"),
            good.replace("\"id\":3", "\"id\":3,\"error\":{}"),
            good.replace("\"method\":", "\"id\":8,\"method\":"),
            format!("{}{}", " ".repeat(262144), good),
            "{".into(),
        ] {
            assert!(query(Vec::new(), bad.as_bytes()).is_none());
        }
        let mut sent = vec![];
        assert!(query(&mut sent, good.replace("chatgpt", "apiKey").as_bytes()).is_none());
        assert!(!String::from_utf8(sent).unwrap().contains("rateLimits"));
        assert!(parse_usage(&json!({"rateLimits":{"planType":"pro"}}), "plus").is_none());
    }

    #[test]
    #[cfg(unix)]
    fn disposable_server_exchanges_lines_and_stops_on_deadline() {
        let root = tempfile::tempdir().unwrap();
        let run = |script: &str, timeout| {
            let mut cmd = Command::new("/bin/bash");
            cmd.current_dir(root.path())
                .env_clear()
                .args(["-c", script]);
            crate::process::exchange(cmd, timeout, &AtomicBool::new(false), |input, output| {
                query(input, output)
            })
        };
        let mut script = String::from("set -eu\n");
        for (i, line) in fixture().lines().enumerate() {
            if i != 1 {
                script.push_str("read -r request\n");
            }
            if i == 2 {
                script.push_str("read -r initialized\n");
            }
            script.push_str(&format!("printf '%s\\n' '{line}'\n"));
        }
        assert_eq!(run(&script, Duration::from_secs(3)).unwrap().plan, "Plus");
        let start = std::time::Instant::now();
        assert!(
            run(
                "read -r request; read -r stalled",
                Duration::from_millis(100)
            )
            .is_none()
        );
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn legacy_window_and_unknown_values() {
        let data = json!({"rateLimits":{"primary":{"usedPercent":100},"secondary":{"usedPercent":101},"credits":{"balance":"private"}}});
        let report = parse_usage(&data, "unknown").unwrap();
        assert_eq!(report.windows.len(), 1);
        assert_eq!(report.windows[0].utilization, Some(1.));
        assert!(report.credits.is_none() && report.included_allowed.is_none());
    }
}
