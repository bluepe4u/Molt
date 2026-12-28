//! OpenAI Sign in with ChatGPT (open-source local clients). Never read a
//! Codex session. OAuth and inference each have their own fixed HTTPS origin.
use super::*;
use reqwest::{Client, RequestBuilder, header::HeaderValue};
use std::sync::atomic::Ordering;
use zeroize::{Zeroize, Zeroizing};
mod login;
mod rs256;
mod vault;

const RESOURCE: &str = "https://api.openai.com/v1";
const TOKEN: &str = "https://auth.openai.com/api/accounts/oauth/token";
const REVOKE: &str = "https://auth.openai.com/api/accounts/oauth/revoke";
const REFRESH_MARGIN: u64 = 120;
const PLAN: &str = "chatgpt.tokens.use.direct";
const SAVED: &str = "ChatGPT credentials saved · access not checked online";
const SIGN_IN: &str =
    "Sign in through Settings → Models → ChatGPT plan. A Codex login or API key is not used.";
const FAILED: &str = "ChatGPT connection failed. No retry or billing fallback.";
const SCOPE: &str =
    "ChatGPT plan access was not granted. Check plan permissions and sign in again.";

#[derive(Serialize, Deserialize)]
struct Account {
    host: uuid::Uuid,
    registration: Option<Registration>,
}
#[derive(Serialize, Deserialize)]
struct Registration {
    client_id: String,
    subject: String,
    tokens: Option<Tokens>,
}
#[derive(Serialize, Deserialize)]
struct Tokens {
    access: String,
    refresh: String,
    expires: u64,
    scope: String,
}
impl Drop for Tokens {
    fn drop(&mut self) {
        self.access.zeroize();
        self.refresh.zeroize();
    }
}
impl Tokens {
    fn valid(&self) -> bool {
        self.scope.split_ascii_whitespace().any(|s| s == PLAN)
            && [&self.access, &self.refresh].iter().all(|s| {
                (16..=24576).contains(&s.len())
                    && !s.starts_with("sk-")
                    && s.bytes().all(|b| b.is_ascii_graphic())
            })
    }
}
fn valid_client(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id != "dynamic_agent_client"
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
#[derive(Deserialize)]
struct Exchange {
    access_token: String,
    refresh_token: String,
    id_token: Option<String>,
    token_type: String,
    scope: String,
    expires_in: u64,
}
impl Drop for Exchange {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
        self.id_token.zeroize();
    }
}
impl Exchange {
    fn tokens(mut self) -> Result<Tokens, String> {
        if !self.token_type.eq_ignore_ascii_case("bearer")
            || !(61..=86400).contains(&self.expires_in)
        {
            return Err(SIGN_IN.into());
        }
        let tokens = Tokens {
            access: std::mem::take(&mut self.access_token),
            refresh: std::mem::take(&mut self.refresh_token),
            scope: self.scope.clone(),
            expires: crate::now() + self.expires_in,
        };
        if !tokens.valid() {
            return Err(SCOPE.into());
        }
        Ok(tokens)
    }
}
fn client() -> Result<Client, String> {
    transport::client_builder()
        .timeout(Duration::from_secs(18))
        .build()
        .map_err(|_| FAILED.into())
}
fn check(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        Err("Stopped".into())
    } else {
        Ok(())
    }
}
fn http(request: RequestBuilder) -> Result<(u16, Zeroizing<Vec<u8>>), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| FAILED)?;
    rt.block_on(async {
        let mut response = request.send().await.map_err(|_| FAILED)?;
        let mut body = Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(|_| FAILED)? {
            if body.len() + chunk.len() > 1024 * 1024 {
                return Err(FAILED.into());
            }
            body.extend_from_slice(&chunk);
        }
        Ok((response.status().as_u16(), body))
    })
}
fn bearer(request: RequestBuilder, token: &str) -> Result<RequestBuilder, String> {
    let value = Zeroizing::new(format!("Bearer {token}"));
    let mut h = HeaderValue::from_str(&value).map_err(|_| SIGN_IN)?;
    h.set_sensitive(true);
    Ok(request.header("authorization", h))
}
fn get(url: &'static str, token: Option<&str>) -> Result<Zeroizing<Vec<u8>>, String> {
    let request = client()?.get(url);
    let request = if let Some(token) = token {
        if url != "https://api.openai.com/v1/models" {
            return Err(FAILED.into());
        }
        bearer(request, token)?
    } else {
        request
    };
    let (status, body) = http(request)?;
    if status != 200 {
        return Err(FAILED.into());
    }
    Ok(body)
}
fn exchange(form: &[(&str, &str)]) -> Result<Exchange, &'static str> {
    let (status, body) =
        http(client().map_err(|_| FAILED)?.post(TOKEN).form(form)).map_err(|_| FAILED)?;
    if status != 200 {
        #[derive(Deserialize)]
        struct Failure {
            error: String,
        }
        if matches!(status, 400 | 401)
            && serde_json::from_slice::<Failure>(&body).is_ok_and(|e| {
                matches!(
                    e.error.as_str(),
                    "invalid_grant"
                        | "invalid_refresh_token"
                        | "token_expired"
                        | "refresh_token_expired"
                        | "refresh_token_invalidated"
                        | "refresh_token_reused"
                )
            })
        {
            return Err(SIGN_IN);
        }
        return Err(FAILED);
    }
    serde_json::from_slice(&body).map_err(|_| FAILED)
}
fn access(stop: &AtomicBool) -> Result<Zeroizing<String>, String> {
    let _lock = vault::lock(stop)?;
    access_locked(&vault::System, stop, exchange)
}
// Keychain can leave the calling thread inside an OS authorization dialog
// indefinitely. Give the lookup worker no request body or dispatch capability.
// A canceled caller drops the receiver. A refresh already underway must still
// finish saving its rotated token under the existing interprocess lock.
fn credential_wait(
    stop: &AtomicBool,
    timeout: Duration,
    lookup: impl FnOnce(&AtomicBool) -> Result<Zeroizing<String>, String> + Send + 'static,
) -> Result<Zeroizing<String>, String> {
    use std::sync::mpsc;
    const TIMED_OUT: &str = "ChatGPT credential lookup timed out. Check for a pending OS permission dialog. No prompt sent.";
    check(stop)?;
    let deadline = std::time::Instant::now() + timeout;
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_stop = cancel.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("plan-access".into())
        .spawn(move || {
            let _ = tx.send(lookup(&worker_stop));
        })
        .map_err(|_| FAILED)?;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if stop.load(Ordering::Relaxed) || remaining.is_zero() {
            cancel.store(true, Ordering::Relaxed);
            check(stop)?;
            return Err(TIMED_OUT.into());
        }
        match rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
            Ok(result) => {
                check(stop)?;
                if std::time::Instant::now() >= deadline {
                    return Err(TIMED_OUT.into());
                }
                return result;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(FAILED.into()),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
        }
    }
}
fn access_locked(
    store: &impl vault::Vault,
    stop: &AtomicBool,
    exchange: impl FnOnce(&[(&str, &str)]) -> Result<Exchange, &'static str>,
) -> Result<Zeroizing<String>, String> {
    check(stop)?;
    if let Some(key) = vault::cached(store)? {
        check(stop)?;
        return Ok(key);
    }
    let mut a = vault::load(store, stop)?.ok_or(SIGN_IN)?;
    check(stop)?;
    let r = a.registration.as_mut().ok_or(SIGN_IN)?;
    let t = r.tokens.as_ref().ok_or(SIGN_IN)?;
    if t.expires > crate::now() + REFRESH_MARGIN {
        let key = Zeroizing::new(t.access.clone());
        vault::remember(store, &a);
        return Ok(key);
    }
    check(stop)?;
    // Rotation is one operation under the lock. Even cancellation must not lose
    // a replacement token after the provider invalidates its predecessor.
    let reply = exchange(&[
        ("grant_type", "refresh_token"),
        ("client_id", &r.client_id),
        ("refresh_token", &t.refresh),
        ("resource", RESOURCE),
    ]);
    let fresh = match reply {
        Err(FAILED) => return Err(FAILED.into()),
        Err(_) => Err(SIGN_IN.into()),
        Ok(x) => x.tokens(),
    };
    r.tokens = match fresh {
        Ok(t) => Some(t),
        Err(e) => {
            r.tokens = None;
            vault::save(store, &a)?;
            return Err(e);
        }
    };
    let access = Zeroizing::new(r.tokens.as_ref().ok_or(SIGN_IN)?.access.clone());
    vault::save(store, &a)?;
    check(stop)?;
    vault::remember(store, &a);
    Ok(access)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlanAction {
    Check,
    SignIn,
    SignOut,
    Models,
}
pub struct PlanStatus {
    pub connected: bool,
    pub notice: &'static str,
    pub models: Option<Vec<(String, String)>>,
}
/// Run on a worker only. The browser callback is supplied by the desktop;
/// neither tokens nor the OAuth redirect cross the presentation boundary.
pub fn plan_connection(
    action: PlanAction,
    stop: &AtomicBool,
    open: impl FnOnce(&str) -> Result<(), String>,
) -> Result<PlanStatus, String> {
    if action == PlanAction::Models {
        let key = credential_wait(stop, Duration::from_secs(60), access)?;
        check(stop)?;
        let body = get("https://api.openai.com/v1/models", Some(&key))?;
        let models = catalog(&body, &key)?;
        return Ok(PlanStatus {
            connected: true,
            notice: "ChatGPT plan models updated",
            models: Some(models),
        });
    }
    let _lock = vault::lock(stop)?;
    if action == PlanAction::Check && vault::cached(&vault::System)?.is_some() {
        return Ok(PlanStatus {
            connected: true,
            notice: SAVED,
            models: None,
        });
    }
    let existing = vault::load(&vault::System, stop)?;
    check(stop)?;
    let new = existing.is_none();
    let mut account = existing.unwrap_or_else(|| Account {
        host: uuid::Uuid::new_v4(),
        registration: None,
    });
    let connected = account
        .registration
        .as_ref()
        .is_some_and(|r| r.tokens.is_some());
    let notice = match action {
        PlanAction::Check => {
            if connected {
                vault::remember(&vault::System, &account);
                SAVED
            } else {
                "Not signed in to ChatGPT in Molt"
            }
        }
        PlanAction::SignIn => {
            if connected {
                return Err("Sign out before reconnecting.".into());
            }
            if new {
                vault::save(&vault::System, &account)?;
            }
            login::authorize(&mut account, stop, open, &vault::System)?;
            vault::remember(&vault::System, &account);
            "Signed in with ChatGPT · list models to check access"
        }
        PlanAction::SignOut => {
            let registration = account.registration.as_mut().ok_or(SIGN_IN)?;
            let tokens = registration.tokens.take().ok_or(SIGN_IN)?;
            let id = registration.client_id.clone();
            vault::save(&vault::System, &account)?;
            let revoked = client()
                .and_then(|c| {
                    http(c.post(REVOKE).form(&[
                        ("token", tokens.refresh.as_str()),
                        ("token_type_hint", "refresh_token"),
                        ("client_id", &id),
                    ]))
                })
                .is_ok_and(|(s, _)| s == 200);
            if revoked {
                "Signed out of ChatGPT"
            } else {
                "Signed out locally. Revocation unconfirmed; disconnect Molt in ChatGPT Settings."
            }
        }
        PlanAction::Models => unreachable!(),
    };
    Ok(PlanStatus {
        connected: account.registration.is_some_and(|r| r.tokens.is_some()),
        notice,
        models: None,
    })
}
fn catalog(body: &[u8], key: &str) -> Result<Vec<(String, String)>, String> {
    #[derive(Deserialize)]
    struct List {
        models: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        slug: String,
        display_name: String,
        visibility: String,
    }
    let list: List = serde_json::from_slice(body).map_err(|_| FAILED)?;
    let mut out = vec![];
    for row in list
        .models
        .into_iter()
        .filter(|r| r.visibility == "list")
        .take(256)
    {
        if !valid_id(&row.slug)
            || row.display_name.len() > 128
            || row.display_name.contains(char::is_control)
            || row.slug.contains(key)
            || row.display_name.contains(key)
        {
            return Err(FAILED.into());
        }
        out.push((row.slug, row.display_name));
    }
    if out.is_empty() {
        return Err("No models listed for this ChatGPT plan.".into());
    }
    Ok(out)
}
fn request(body: Vec<u8>, key: &str) -> Result<RequestBuilder, String> {
    let c = transport::client_builder().build().map_err(|_| FAILED)?;
    bearer(
        c.post("https://api.openai.com/v1/responses")
            .header("content-type", "application/json")
            .body(body),
        key,
    )
}
pub(super) fn send(
    body: Vec<u8>,
    stop: &AtomicBool,
    sink: Option<Sink>,
    limits: Limits,
) -> Result<String, String> {
    let started = std::time::Instant::now();
    let wait = Duration::from_secs(
        limits
            .inference_idle_s
            .min(limits.inference_total_s)
            .min(60),
    );
    let key = credential_wait(stop, wait, access)?;
    check(stop)?;
    let request = request(body, &key)?;
    let sink = sink.unwrap_or_else(|| Arc::new(|_| {}));
    transport::execute_remaining(
        request,
        transport::Route::ChatGPT,
        stop,
        Some(sink),
        Some(&key),
        limits,
        started.elapsed(),
    )
}

#[cfg(test)]
mod tests;
