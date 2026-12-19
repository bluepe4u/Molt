//! On-demand, read-only account probes. No inference, persisted identity or billing authority.
use super::*;
pub type Status = Result<&'static str, &'static str>;
const FAILED: &str = "Couldn’t verify account. Check the CLI and try again.";

pub fn refresh(stop: &AtomicBool) -> Status {
    let root = tempfile::tempdir().map_err(|_| FAILED)?;
    let cli = executable("claude").map_err(|_| "Install Claude Code first.")?;
    if fable::overridden() {
        return Err("API or gateway override detected. Subscription use is ambiguous.");
    }
    let out = fable::auth(&cli, root.path(), stop).ok_or(FAILED)?;
    claude(&out.stdout, out.status.success())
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
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_status_is_informational_and_redacted() {
        let mut data = json!({"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"max","email":"private"});
        let read = |data: &Value, success| claude(&data.to_string(), success);
        assert_eq!(read(&data, true).unwrap(), "Max");
        assert!(read(&data, false).is_err());
        data["subscriptionType"] = json!("private");
        assert_eq!(read(&data, true).unwrap(), "Tier unknown");
        data["authMethod"] = json!("api_key");
        assert!(read(&data, true).is_err());
        assert!(
            read(&json!({"loggedIn":false}), false)
                .unwrap_err()
                .contains("Signed out")
        );
        assert!(claude("private", true).is_err());
    }
}
