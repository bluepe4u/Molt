//! Never log or persist the CLI status response. It can contain account identifiers.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Max,
    Pro,
}
const UNKNOWN: &str = "Cannot verify a Claude Max or Pro subscription. Check `claude auth status` or choose another model. No request sent.";

fn parse(text: &str) -> Result<Tier, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Status {
        logged_in: bool,
        auth_method: String,
        subscription_type: String,
        api_provider: Option<String>,
    }
    let status: Status = serde_json::from_str(text).map_err(|_| UNKNOWN)?;
    if !status.logged_in
        || status.auth_method != "claude.ai"
        || status
            .api_provider
            .as_deref()
            .is_some_and(|p| p != "firstParty")
    {
        return Err(UNKNOWN.into());
    }
    match status.subscription_type.to_ascii_lowercase().as_str() {
        "max" => Ok(Tier::Max),
        "pro" => Ok(Tier::Pro),
        _ => Err(UNKNOWN.into()),
    }
}

pub fn check_tier(cwd: &Path) -> Result<Tier, String> {
    if cfg!(test) {
        return Err(UNKNOWN.into());
    }
    status(&executable("claude")?, cwd, &AtomicBool::new(false))
}
pub(super) fn status(cli: &Path, cwd: &Path, stop: &AtomicBool) -> Result<Tier, String> {
    // Print mode may prefer an API credential even when interactive Claude is signed in.
    if overridden() {
        return Err("Fable needs an unambiguous Claude subscription. Remove API or gateway overrides and restart Molt. No request sent.".into());
    }
    let out = auth(cli, cwd, stop).ok_or(UNKNOWN)?;
    if !out.status.success() {
        return Err(UNKNOWN.into());
    }
    parse(&out.stdout)
}

pub(super) fn overridden() -> bool {
    [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
}

pub(super) fn auth(cli: &Path, cwd: &Path, stop: &AtomicBool) -> Option<crate::process::Output> {
    let mut cmd = Command::new(cli);
    cmd.current_dir(cwd).args([
        "--safe-mode",
        "--restricted",
        "--strict-mcp-config",
        "auth",
        "status",
        "--json",
    ]);
    capture(cmd, None, 65536, Duration::from_secs(8), stop).ok()
}

pub(super) fn verify(authorized: Option<Tier>, actual: Tier) -> Result<(), String> {
    if authorized != Some(actual) {
        return Err("Fable plan changed or consent missing. No request sent. Review your plan and send again.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_verified_subscriptions_can_use_fable() {
        let pro = r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"pro","email":"private"}"#;
        assert_eq!(parse(pro), Ok(Tier::Pro));
        assert_eq!(parse(&pro.replace("\"pro\"", "\"max\"")), Ok(Tier::Max));
        for bad in [
            pro.replace("true", "false"),
            pro.replace("claude.ai", "api_key"),
            pro.replace("pro\"", "team\""),
            pro.replace("firstParty", "bedrock"),
            pro.replace("subscriptionType", "missing"),
            format!("{pro}{pro}"),
            "{}".into(),
        ] {
            assert!(!parse(&bad).unwrap_err().contains("private"));
        }
        for tier in [Tier::Max, Tier::Pro] {
            assert!(verify(None, tier).is_err());
            assert!(verify(Some(tier), tier).is_ok());
        }
        assert!(verify(Some(Tier::Max), Tier::Pro).is_err());
        assert!(verify(Some(Tier::Pro), Tier::Max).is_err());
    }
}
