//! Browser authorization is a deliberate Settings action. Only a loopback
//! browser redirect carrying this attempt's state can supply the code.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use reqwest::Url;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    time::Instant,
};

const REGISTER: &str = "dynamic_agent_client";
const AUTH: &str = "https://auth.openai.com/api/accounts/authorize";
const INVALID: &str = "ChatGPT sign-in could not be verified. Start sign-in again.";
const DENIED: &str = "ChatGPT sign-in was declined or cancelled.";
fn random() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| INVALID)?;
    Ok(B64.encode(bytes))
}
struct Attempt {
    redirect: String,
    state: String,
    nonce: String,
    verifier: Zeroizing<String>,
    client_id: Option<String>,
}
impl Attempt {
    fn new(port: u16, client_id: Option<String>) -> Result<Self, String> {
        Ok(Self {
            redirect: format!("http://127.0.0.1:{port}/auth/callback"),
            state: random()?,
            nonce: random()?,
            verifier: Zeroizing::new(random()?),
            client_id,
        })
    }
    fn url(&self, host: uuid::Uuid) -> Url {
        let mut url = Url::parse(AUTH).unwrap();
        let challenge = B64.encode(Sha256::digest(self.verifier.as_bytes()));
        url.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", self.client_id.as_deref().unwrap_or(REGISTER)),
            ("ext_agent_host_id", host.urn().to_string().as_str()),
            ("redirect_uri", self.redirect.as_str()),
            (
                "scope",
                "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct",
            ),
            ("resource", RESOURCE),
            ("state", &self.state),
            ("nonce", &self.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        if self.client_id.is_none() {
            url.query_pairs_mut().append_pair("agent_name_hint", "Molt");
        }
        url
    }
    fn parse(&self, request: &str) -> Result<Option<Grant>, String> {
        let Some(target) = request
            .strip_prefix("GET ")
            .and_then(|s| s.split_once(" HTTP/1."))
            .map(|p| p.0)
        else {
            return Ok(None);
        };
        let Some(query) = target.strip_prefix("/auth/callback?") else {
            return Ok(None);
        };
        let mut url = Url::parse(&self.redirect).map_err(|_| INVALID)?;
        url.set_query(Some(query));
        let mut fields = std::collections::HashMap::new();
        for (k, v) in url.query_pairs() {
            if fields.insert(k, v).is_some() {
                return Ok(None);
            }
        }
        if fields.get("state").map(|s| s.as_ref()) != Some(self.state.as_str()) {
            return Ok(None);
        }
        if fields.contains_key("error") {
            return Err(DENIED.into());
        }
        let code = fields.get("code").ok_or(INVALID)?;
        if code.is_empty() || !code.bytes().all(|c| c.is_ascii_graphic()) {
            return Err(INVALID.into());
        }
        let supplied = fields.get("client_id").map(|s| s.as_ref());
        let id = supplied.or(self.client_id.as_deref()).ok_or(INVALID)?;
        if !valid_client(id) || self.client_id.as_ref().is_some_and(|old| old != id) {
            return Err(INVALID.into());
        }
        Ok(Some(Grant {
            code: Zeroizing::new(code.to_string()),
            client_id: id.into(),
        }))
    }
    fn receive(&self, stream: &mut TcpStream) -> Result<Option<Grant>, String> {
        // Accepted sockets can inherit nonblocking mode. Only the listener
        // should poll; allow the worker to wait briefly for split headers.
        let timeout = Some(Duration::from_millis(400));
        stream.set_nonblocking(false).map_err(|_| INVALID)?;
        stream.set_read_timeout(timeout).map_err(|_| INVALID)?;
        stream.set_write_timeout(timeout).map_err(|_| INVALID)?;
        let mut buf = Zeroizing::new([0u8; 16384]);
        let mut n = 0;
        let start = Instant::now();
        while n < buf.len() && start.elapsed() < Duration::from_secs(1) {
            match stream.read(&mut buf[n..]) {
                Ok(0) | Err(_) => return Ok(None),
                Ok(k) => n += k,
            }
            if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let Some(headers) = std::str::from_utf8(&buf[..n])
            .ok()
            .and_then(|s| s.split_once("\r\n\r\n"))
            .map(|(s, _)| s)
        else {
            return Ok(None);
        };
        let host = self
            .redirect
            .trim_start_matches("http://")
            .trim_end_matches("/auth/callback");
        let mut lines = headers.lines();
        let first = lines.next().unwrap_or_default();
        let mut hosts = lines
            .filter_map(|line| line.split_once(':'))
            .filter(|(key, _)| key.eq_ignore_ascii_case("Host"));
        if hosts.next().is_some_and(|(_, v)| v.trim() == host) && hosts.next().is_none() {
            self.parse(first)
        } else {
            Ok(None)
        }
    }
}

// Never echo OAuth parameters or provider errors into the browser.
fn respond(mut stream: TcpStream, success: bool) {
    let (status, msg) = if success {
        (
            "200 OK",
            "Signed in with ChatGPT. You can close this tab and return to Molt.",
        )
    } else {
        (
            "400 Bad Request",
            "Sign-in did not finish. Check Settings → Models → ChatGPT plan in Molt.",
        )
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\n{msg}"
    );
}
struct Grant {
    code: Zeroizing<String>,
    client_id: String,
}

pub(super) fn authorize(
    account: &mut Account,
    stop: &AtomicBool,
    open: impl FnOnce(&str) -> Result<(), String>,
    store: &impl vault::Vault,
) -> Result<(), String> {
    let client_id = account.registration.as_ref().map(|r| r.client_id.clone());
    with_callback(account.host, client_id, stop, open, |attempt, grant| {
        let registration = register(account, stop, attempt, grant)?;
        check(stop)?;
        account.registration = Some(registration);
        vault::save(store, account)
    })
}

fn with_callback(
    host: uuid::Uuid,
    client_id: Option<String>,
    stop: &AtomicBool,
    open: impl FnOnce(&str) -> Result<(), String>,
    finish: impl FnOnce(Attempt, Grant) -> Result<(), String>,
) -> Result<(), String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .map_err(|_| "Cannot start the ChatGPT loopback callback.")?;
    listener.set_nonblocking(true).map_err(|_| INVALID)?;
    let a = Attempt::new(
        listener.local_addr().map_err(|_| INVALID)?.port(),
        client_id,
    )?;
    check(stop)?;
    open(a.url(host).as_str())?;
    let start = Instant::now();
    let (grant, stream) = loop {
        check(stop)?;
        if start.elapsed() >= Duration::from_secs(if cfg!(test) { 3 } else { 300 }) {
            return Err("ChatGPT sign-in timed out.".into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => match a.receive(&mut stream) {
                Ok(Some(grant)) => break (grant, stream),
                Ok(None) => respond(stream, false),
                Err(e) => {
                    respond(stream, false);
                    return Err(e);
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(60))
            }
            Err(_) => return Err(INVALID.into()),
        }
    };
    // Stop accepting codes immediately, but acknowledge success only after
    // verifying the identity and committing credentials to the OS store.
    drop(listener);
    let result = check(stop).and_then(|()| finish(a, grant));
    respond(stream, result.is_ok());
    result
}

fn register(
    account: &Account,
    stop: &AtomicBool,
    a: Attempt,
    grant: Grant,
) -> Result<Registration, String> {
    let reply = exchange(&[
        ("grant_type", "authorization_code"),
        ("client_id", &grant.client_id),
        ("code", &grant.code),
        ("code_verifier", &a.verifier),
        ("redirect_uri", &a.redirect),
        ("resource", RESOURCE),
    ])
    .map_err(|_| "ChatGPT code exchange failed. Start sign-in again.")?;
    check(stop)?;
    let jwks = get("https://auth.openai.com/.well-known/jwks.json", None).map_err(
        |_| "Could not load OpenAI’s signing keys. Check your connection and sign in again.",
    )?;
    let subject = verify(
        reply.id_token.as_deref().ok_or(INVALID)?,
        &grant.client_id,
        &a.nonce,
        &jwks,
    )?;
    if account
        .registration
        .as_ref()
        .is_some_and(|r| r.subject != subject)
    {
        return Err(INVALID.into());
    }
    Ok(Registration {
        client_id: grant.client_id,
        subject,
        tokens: Some(reply.tokens()?),
    })
}

fn verify(raw: &str, client_id: &str, nonce: &str, jwks: &[u8]) -> Result<String, String> {
    use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
    // OIDC permits a string or array. Molt trusts only its own issued client.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Audience {
        Single(String),
        Array([String; 1]),
    }
    #[derive(Deserialize)]
    struct Claims {
        sub: String,
        nonce: String,
        iat: u64,
        aud: Audience,
        azp: Option<String>,
    }
    let header = decode_header(raw).map_err(|_| INVALID)?;
    let kid = header.kid.ok_or(INVALID)?;
    if header.alg != Algorithm::RS256 || kid.is_empty() {
        return Err(INVALID.into());
    }
    let keys: Value = serde_json::from_slice(jwks).map_err(|_| INVALID)?;
    let mut matching = keys["keys"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .filter(|k| k["kid"] == kid);
    let key = matching.next().ok_or(INVALID)?;
    if matching.next().is_some()
        || key["kty"] != "RSA"
        || (!key["use"].is_null() && key["use"] != "sig")
        || (!key["alg"].is_null() && key["alg"] != "RS256")
    {
        return Err(INVALID.into());
    }
    let key = DecodingKey::from_rsa_components(
        key["n"].as_str().ok_or(INVALID)?,
        key["e"].as_str().ok_or(INVALID)?,
    )
    .map_err(|_| INVALID)?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    validation.set_issuer(&["https://auth.openai.com"]);
    validation.set_audience(&[client_id]);
    validation.validate_nbf = true;
    validation.leeway = 0;
    let c = decode::<Claims>(raw, &key, &validation)
        .map_err(|_| INVALID)?
        .claims;
    let (Audience::Single(aud) | Audience::Array([aud])) = c.aud;
    if c.nonce != nonce
        || aud != client_id
        || c.azp.is_some_and(|party| party != client_id)
        || c.sub.trim().is_empty()
        || c.iat > crate::now() + 60
    {
        return Err(INVALID.into());
    }
    Ok(c.sub)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_fixture_checks_identity_nonce_audience_and_expiry() {
        // Generated once with a disposable RSA key. No real identity or credentials.
        let keys=br#"{"keys":[{"kty":"RSA","e":"AQAB","kid":"fixture","n":"tX-L2ZeFr5PuNcLPMUezbWs-kchNyHIVkfjxScRX6Ge8tP0azHMe24NRXhjraueDLFu2YEfRnLlc1PNwpNFzyhVN5ox_pbfAfkeTlP8kQuxdM1s3kQ7ONAmJH9ZqcLres2xu7baWeeBsIN9girMg-LPM5-kq2-sammtWQ_0FiIbw67ztdZakXZ5-ZKByumFwkZ7au7BDiWtaT-mqqgHB3dm8_vsJXmcQHHtavSni2GbGvtR3DYPmPsZhwNK-9B0qnYNyEudwFOn2AhxRwhwJfrL3Yz3mmAnTNGdftkhWatyc3GaOfvIXVeveOlTjdQGZiVZr77Wl9YrWDK_Bs7c5_Q"}]}"#;
        let valid = "eyJhbGciOiJSUzI1NiIsImtpZCI6ImZpeHR1cmUifQ.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6InRlc3Qtb25seSIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwibm9uY2UiOiJvZmZsaW5lIiwiaWF0IjoxNzAwMDAwMDAwLCJleHAiOjQxMDI0NDQ4MDB9.AkBbL2xlF8MoCgUcKQT6UQdZ27NC_4msOPNDTU7chyc2qfmTzul9yylvVhdDt9kuo92_n3HJCuVZq87ewrkjREXIreLtLvB3Q5H8jtGtBoSWf9K2kUUp6DcDKFPagwXElSFt_ctMtJxSIGSoq0gMdsUMs1ZgrQLiPQSBgxHJFRUN7b6ZHIhICfd0XYYdHFtM1h8GiD04bRr-hjjras4Yl7lUsM0x3iCJaoyDkq2DUnOdTON2Jqj480R8YDmyBgHmcQUGOy2oV0Lgf5NLMzGWnE5NXdYm9gne2rQmJAu1qt7l8tPZavPOMBKrbK-yPUQvfXxWEqANiqBoPdfZmlifoQ";
        let expired = "eyJhbGciOiJSUzI1NiIsImtpZCI6ImZpeHR1cmUifQ.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6InRlc3Qtb25seSIsImF1ZCI6Im9haWFwcF9maXh0dXJlIiwibm9uY2UiOiJvZmZsaW5lIiwiaWF0IjoxNzAwMDAwMDAwLCJleHAiOjE3MDAwMDM2MDB9.UvPssg1qkY1nfWMe1srsj_yO8Ta_EVKdAP5ZvJPXeIJNWTPccxBcw8gHWIbd_ibQr3oHvK1lmeDLYAhnGv2rCrBuZaqc99CcyjLcxbaGM-ayhwgpMSecmTcQ8GBuhCIguHXYrc_BYBESsX21twQRZ1hb0mT_MNTunjdL9XLD2GyDVAhctJ81ywjPTq7kv0KlF0f17kGmW463QReEvFtUKTjMw8_7BFKsqDd-hsXFL__b8LmPsz1mbpCyuYfFjjU0lcw7v14ZZ0TgMNPX_57dnm1Nk-Fz2l25O8utFGTp4jkGmNAT7DHIu6BahbzdT9HRjK2FrKRCgHSXCSLEUybyHQ";
        assert_eq!(
            verify(valid, "oaiapp_fixture", "offline", keys).unwrap(),
            "test-only"
        );
        assert!(verify(valid, "wrong", "offline", keys).is_err());
        assert!(verify(valid, "oaiapp_fixture", "wrong", keys).is_err());
        assert!(verify(expired, "oaiapp_fixture", "offline", keys).is_err());
        assert!(verify(&format!("{valid}X"), "oaiapp_fixture", "offline", keys).is_err());
    }
    #[test]
    fn signed_openai_array_audience_is_bound_to_the_issued_client() {
        // Disposable signing key; OpenAI's sample ID token uses aud: [client_id].
        let keys = br#"{"keys":[{"kty":"RSA","e":"AQAB","kid":"fixture","n":"oHd7K8lbfg7lsiY_4j1UE34yRlp-aGFaYpib0IpBJLmek1F3U1fVMrWd3ZRyQEN-ULSBeHGvY5Axt63PjpyIl9mwm21ob6IpT1-TTR8tabEkVFwZxJl54AXusH6dXA1TKidcMt-2GSWVDZoD2pVFH0xspcoRl2Dd4fv1LKdvCAkwBWux2rBOJxH7OJjmuxrJWYnTzC8JJskatmoz9gSge1rpcW7nLvIdRvAz_6LnBeuauyEGSB5uF8hCcX_Ql1k4nwf3_sTepMS1QUbpwd6wi-1cPS7mWIwrP1TggQeYpY9_tH0IIbe2zCv-gIVHg43-ArlJg_pkXH0ImevvNdBpfQ"}]}"#;
        let valid = "eyJhbGciOiJSUzI1NiIsImtpZCI6ImZpeHR1cmUifQ.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6InRlc3Qtb25seSIsImF1ZCI6WyJvYWlhcHBfZml4dHVyZSJdLCJub25jZSI6Im9mZmxpbmUiLCJpYXQiOjE3MDAwMDAwMDAsImV4cCI6NDEwMjQ0NDgwMH0.PBowkxd-6Rvz2tyDp2XE8RvO87gmlQzfR4eI6PYb0Crkcukpp9-SwuyFCImOEWTAOThQWvwYxl_f2j7-DlmrZGbcy0QKxjB7yDiyd0ePoTN_Cwk73Ue1SNugGmxRDsqaYcU_1YgWvadDy185-LVGTmQHoeYItpn_fvkDTRKZtEvQFZi169guIqy2TlOU13QM2_HBn7f0KxkIdJtAZnxJg2plaW0DAr_YtxO1V2Z3jPJJfz9ODDP5jFkG5cefUSKsG1yaD2eVWUadh2OKramP-LHcAQpnciTM_pG8oR5d7vzkWWtuuQNzUZqQ1nAmpBB7zdYrst16Y71ccnmO4S5cIg";
        assert_eq!(
            verify(valid, "oaiapp_fixture", "offline", keys).unwrap(),
            "test-only"
        );
        assert!(verify(valid, "other", "offline", keys).is_err());
        assert!(verify(valid, "oaiapp_fixture", "other", keys).is_err());
    }
    #[test]
    fn registration_uses_fresh_pkce_state_and_nonce_and_rejects_misbinding() {
        let host = uuid::Uuid::new_v4();
        let a = Attempt::new(1455, None).unwrap();
        let u = a.url(host);
        assert_eq!(u.origin().ascii_serialization(), "https://auth.openai.com");
        let pairs = u.query_pairs().collect::<std::collections::HashMap<_, _>>();
        assert_eq!(pairs["redirect_uri"], "http://127.0.0.1:1455/auth/callback");
        assert_eq!(pairs["agent_name_hint"], "Molt");
        assert_eq!(pairs["client_id"], REGISTER);
        assert_eq!(pairs["ext_agent_host_id"], host.urn().to_string());
        assert_eq!(pairs["resource"], RESOURCE);
        assert!(pairs["scope"].split_ascii_whitespace().any(|s| s == PLAN));
        assert_eq!(
            pairs["code_challenge"],
            B64.encode(Sha256::digest(a.verifier.as_bytes()))
        );
        assert!(!u.as_str().contains(&*a.verifier));
        let cb = |extra: &str| {
            a.parse(&format!(
                "GET /auth/callback?state={}&{extra} HTTP/1.1",
                a.state
            ))
        };
        assert!(cb("code=test").is_err());
        assert!(cb("code=test&client_id=dynamic_agent_client").is_err());
        assert!(
            cb("code=test&client_id=oaiapp_fixture&state=bad")
                .unwrap()
                .is_none()
        );
        assert!(cb("error=access_denied&code=test").is_err());
        let issued = cb("code=test&client_id=oaiapp_fixture").unwrap().unwrap();
        let b = Attempt::new(50010, Some(issued.client_id)).unwrap();
        assert_ne!(a.state, b.state);
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.verifier, b.verifier);
        assert!(!b.url(host).as_str().contains("agent_name_hint"));
        let msg = |state: &str, extra: &str| {
            b.parse(&format!(
                "GET /auth/callback?state={state}&code=x{extra} HTTP/1.1"
            ))
        };
        assert!(msg(&a.state, "").unwrap().is_none());
        assert!(msg(&b.state, "&client_id=other").is_err());
        assert_eq!(
            msg(&b.state, "").unwrap().unwrap().client_id,
            "oaiapp_fixture"
        );
        assert!(verify("invalid", "fixture", &a.nonce, b"{}").is_err());
    }
    #[test]
    fn a_nonblocking_listener_can_receive_split_callback_headers() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let a = Attempt::new(addr.port(), Some("oaiapp_fixture".into())).unwrap();
        let mut client = TcpStream::connect(addr).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        // Simulate platforms where accept inherits the listener's mode.
        stream.set_nonblocking(true).unwrap();
        write!(
            client,
            "GET /auth/callback?code=x&state={} HTTP/1.1\r\n",
            a.state
        )
        .unwrap();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            write!(client, "Host: {addr}\r\n\r\n").unwrap();
        });
        let result = a.receive(&mut stream);
        writer.join().unwrap();
        assert!(matches!(result, Ok(Some(_))));
    }
    fn redirect(url: &str, host: &str, params: &str) -> TcpStream {
        let url = Url::parse(url).unwrap();
        let pairs = url
            .query_pairs()
            .collect::<std::collections::HashMap<_, _>>();
        let uri = Url::parse(&pairs["redirect_uri"]).unwrap();
        let port = uri.port().unwrap();
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let state = &pairs["state"];
        write!(
            client,
            "GET /auth/callback?{params}&state={state} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n"
        )
        .unwrap();
        client
    }
    #[test]
    fn browser_reports_the_final_result_not_just_receipt_of_a_code() {
        for saved in [true, false] {
            let mut client = None;
            let result = with_callback(
                uuid::Uuid::new_v4(),
                None,
                &AtomicBool::new(false),
                |url| {
                    client = Some(redirect(
                        url,
                        "127.0.0.1",
                        "code=private-code&client_id=oaiapp_fixture",
                    ));
                    Ok(())
                },
                |_, grant| {
                    assert_eq!(grant.client_id, "oaiapp_fixture");
                    if saved {
                        Ok(())
                    } else {
                        Err("private failure".into())
                    }
                },
            );
            assert_eq!(result.is_ok(), saved);
            let mut response = String::new();
            client.unwrap().read_to_string(&mut response).unwrap();
            assert_eq!(response.starts_with("HTTP/1.1 200 OK"), saved);
            assert_eq!(response.contains("Signed in with ChatGPT"), saved);
            assert_eq!(response.contains("Sign-in did not finish"), !saved);
            assert!(response.contains("Cache-Control: no-store"));
            assert!(!response.contains("private") && !response.contains("oaiapp_fixture"));
        }
    }
    #[test]
    fn cancel_and_denial_close_the_callback_without_a_token_request() {
        let stopped = AtomicBool::new(false);
        let err = with_callback(
            uuid::Uuid::new_v4(),
            None,
            &stopped,
            |url| {
                redirect(url, "wrong", "code=x&client_id=oaiapp_fixture");
                redirect(url, "127.0.0.1", "error=access_denied");
                Ok(())
            },
            |_, _| panic!("unexpected exchange"),
        )
        .err();
        assert_eq!(err.as_deref(), Some(DENIED));
        let err = with_callback(
            uuid::Uuid::new_v4(),
            None,
            &stopped,
            |_| {
                stopped.store(true, Ordering::Relaxed);
                Ok(())
            },
            |_, _| panic!("unexpected exchange"),
        )
        .err();
        assert_eq!(err.as_deref(), Some("Stopped"));
    }
}
