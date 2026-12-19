//! Only first-party HTTPS routes can reach this module. No caller-supplied URL,
//! process arguments, environment keys, CLI sessions or plaintext fallback.
use super::transport::client_builder;
use super::*;
use reqwest::{Client, RequestBuilder, header::HeaderValue};
use std::sync::atomic::Ordering;
use zeroize::Zeroizing;

const SERVICE: &str = "com.bluepe4u.Molt.api.v1";
const UNAVAILABLE: &str = "OS credential store unavailable or access denied. Unlock it and retry.";
const INVALID_KEY: &str = "Enter a valid single-line API key for this service.";
const NO_KEY: &str = "No API key saved for this provider. Open Settings → Models → Direct API.";

impl Protocol {
    pub fn host(self) -> &'static str {
        match self {
            Self::Anthropic => "api.anthropic.com",
            Self::OpenAI => "api.openai.com",
            Self::Gemini => "generativelanguage.googleapis.com",
        }
    }
    fn entry(self) -> Result<keyring::Entry, String> {
        if cfg!(test) {
            return Err("Real OS credentials disabled in tests".into());
        }
        keyring::Entry::new(SERVICE, self.host()).map_err(|_| UNAVAILABLE.into())
    }
    /// Blocking OS operations: always use a worker, never the render thread.
    pub fn manage_key(self, operation: KeyAction) -> Result<&'static str, String> {
        manage(self, &self.entry()?, operation)
    }
}

pub enum KeyAction {
    Check,
    Save(Zeroizing<String>),
    Delete,
}
fn check_secret(protocol: Protocol, key: &str) -> Result<(), String> {
    if !(12..=2048).contains(&key.len())
        || !key.bytes().all(|c| c.is_ascii_graphic())
        || match protocol {
            Protocol::Anthropic => !key.starts_with("sk-ant-api"),
            Protocol::OpenAI => !key.starts_with("sk-") || key.starts_with("sk-ant-"),
            Protocol::Gemini => !(key.starts_with("AIza") || key.starts_with("AQ.")),
        }
    {
        return Err(INVALID_KEY.into());
    }
    Ok(())
}
fn read(protocol: Protocol, entry: &keyring::Entry) -> Result<Zeroizing<String>, String> {
    let key = Zeroizing::new(entry.get_password().map_err(|e| match e {
        keyring::Error::NoEntry => NO_KEY,
        _ => UNAVAILABLE,
    })?);
    check_secret(protocol, &key)?;
    Ok(key)
}
fn manage(
    protocol: Protocol,
    entry: &keyring::Entry,
    op: KeyAction,
) -> Result<&'static str, String> {
    match op {
        KeyAction::Check => {
            read(protocol, entry)?;
            Ok("Stored on this device · not verified online")
        }
        KeyAction::Save(key) => {
            check_secret(protocol, &key)?;
            entry.set_password(&key).map_err(|_| UNAVAILABLE)?;
            Ok("API key saved in the OS credential store.")
        }
        KeyAction::Delete => {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => (),
                Err(_) => return Err(UNAVAILABLE.into()),
            };
            Ok("Key removed from this device. Chats are unchanged.")
        }
    }
}
fn client() -> Result<Client, String> {
    client_builder()
        .build()
        .map_err(|_| "Cannot initialize HTTPS.".into())
}
fn prepare(
    client: &Client,
    p: Protocol,
    id: &str,
    key: &str,
    body: Vec<u8>,
    streaming: bool,
) -> Result<RequestBuilder, String> {
    check_secret(p, key)?;
    if !valid_id(id) {
        return Err("Invalid model ID".into());
    }
    let path = if streaming {
        p.stream_path(id)
    } else {
        p.path(id)
    };
    let url = format!("https://{}{path}", p.host());
    let mut request = client.post(url).header("content-type", "application/json");
    let name = match p {
        Protocol::Anthropic => {
            request = request.header("anthropic-version", "2023-06-01");
            "x-api-key"
        }
        Protocol::OpenAI => "authorization",
        Protocol::Gemini => "x-goog-api-key",
    };
    let bearer;
    let value = if p == Protocol::OpenAI {
        bearer = Zeroizing::new(format!("Bearer {key}"));
        bearer.as_str()
    } else {
        key
    };
    let mut header = HeaderValue::from_str(value).map_err(|_| INVALID_KEY)?;
    header.set_sensitive(true);
    Ok(request.header(name, header).body(body))
}
pub(super) fn send(
    p: Protocol,
    id: &str,
    body: Vec<u8>,
    stop: &AtomicBool,
    sink: Option<Sink>,
    limits: Limits,
) -> Result<String, String> {
    if stop.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    let key = read(p, &p.entry()?)?;
    if stop.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    let request = prepare(&client()?, p, id, &key, body, sink.is_some())?;
    transport::execute(
        request,
        transport::Route::Api(p),
        stop,
        sink,
        Some(&key),
        limits,
    )
}

/// A separate one-request check. No task, transcript, cwd, system prompt, or tools.
pub fn verify(model: &Model, stop: &AtomicBool) -> Result<String, String> {
    let Provider::Direct(p) = model.provider else {
        return Err("Direct model required.".into());
    };
    if !model.valid() {
        return Err("Invalid model".into());
    }
    let body = probe(p, model);
    let text = send(p, &model.id, body, stop, None, Limits::legacy())?;
    let reply = decode(p, model, &text)?;
    if !matches!(reply.intent, Intent::Answer) || reply.result.trim() != "MOLT_OK" {
        return Err("Unexpected verification reply. No retry made.".into());
    }
    let u = reply.usage;
    let cost = model
        .estimate(&u)
        .map_or_else(|| "no price".into(), |usd| format!("~${usd:.6}"));
    Ok(format!(
        "Verified · {} input · {} output · {cost}",
        u.context(),
        u.output_tokens
    ))
}
fn probe(p: Protocol, model: &Model) -> Vec<u8> {
    let prompt = "Reply with exactly MOLT_OK";
    let mut data = match p {
        Protocol::Anthropic => {
            json!({"model":model.id,"messages":[{"role":"user","content":prompt}],"max_tokens":512})
        }
        Protocol::OpenAI => {
            json!({"model":model.id,"input":prompt,"store":false,"max_output_tokens":512})
        }
        Protocol::Gemini => {
            json!({"contents":[{"role":"user","parts":[{"text":prompt}]}],"generationConfig":{"maxOutputTokens":512}})
        }
    };
    configure(&mut data, p, model);
    data.to_string().into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fake(p: Protocol) -> &'static str {
        match p {
            Protocol::Anthropic => "sk-ant-api-fixture-only",
            Protocol::OpenAI => "sk-proj-fixture-only",
            Protocol::Gemini => "AIza-fixture-only",
        }
    }
    #[test]
    fn isolated_vault_save_read_replace_delete_and_reject_wrong_family() {
        for p in Protocol::ALL {
            let entry = keyring::Entry::new_with_credential(
                Box::<keyring::mock::MockCredential>::default(),
            );
            assert!(manage(p, &entry, KeyAction::Check).is_err());
            for suffix in ["", "-replacement"] {
                let value = format!("{}{suffix}", fake(p));
                let status =
                    manage(p, &entry, KeyAction::Save(Zeroizing::new(value.clone()))).unwrap();
                assert!(!status.contains(&value));
                assert_eq!(*read(p, &entry).unwrap(), value);
                assert!(manage(p, &entry, KeyAction::Check).is_ok());
                assert!(check_secret(p, &format!("{}\ninjected", value)).is_err());
                for other in Protocol::ALL {
                    if p != other {
                        assert!(check_secret(other, &value).is_err());
                    }
                }
            }
            manage(p, &entry, KeyAction::Delete).unwrap();
            assert!(read(p, &entry).is_err());
            assert!(p.entry().is_err());
        }
    }
    #[test]
    fn only_fixed_origins_get_sensitive_headers_and_probe_contains_no_project() {
        let client = client().unwrap();
        for (p, expected, header) in [
            (
                Protocol::Anthropic,
                "https://api.anthropic.com/v1/messages",
                "x-api-key",
            ),
            (
                Protocol::OpenAI,
                "https://api.openai.com/v1/responses",
                "authorization",
            ),
            (
                Protocol::Gemini,
                "https://generativelanguage.googleapis.com/v1beta/models/example:generateContent",
                "x-goog-api-key",
            ),
        ] {
            let m = p.direct("example").unwrap();
            let body = probe(p, &m);
            let text = std::str::from_utf8(&body).unwrap();
            assert!(text.contains("MOLT_OK") && text.contains("512"));
            for forbidden in ["cwd", "tools", "shell", "attachment", "history", fake(p)] {
                assert!(!text.contains(forbidden));
            }
            let req = prepare(&client, p, &m.id, fake(p), body, false)
                .unwrap()
                .build()
                .unwrap();
            assert_eq!(req.method(), reqwest::Method::POST);
            assert_eq!(req.url().as_str(), expected);
            let live = prepare(&client, p, &m.id, fake(p), vec![], true)
                .unwrap()
                .build()
                .unwrap();
            assert_eq!(
                live.url().as_str(),
                expected.replace(":generateContent", ":streamGenerateContent?alt=sse")
            );
            assert!(live.headers()[header].is_sensitive());
            assert!(req.headers()[header].is_sensitive());
            assert!(req.headers()[header].to_str().unwrap().ends_with(fake(p)));
            assert!(!format!("{req:?}").contains(fake(p)));
            assert!(prepare(&client, p, "../other?key", fake(p), vec![], false).is_err());
            assert!(!m.authorized(Some(Consent::Api(Gateway {
                protocol: p,
                port: 8181
            }))));
            assert!(m.authorized(Some(Consent::Direct(p))));
            assert!(!m.authorized(None));
            assert!(verify(&m, &AtomicBool::new(true)).is_err());
        }
    }
}

#[cfg(test)]
mod tls_fixture {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };
    fn exchange(status: u16, trust_fixture: bool, sink: Option<Sink>) -> Result<String, String> {
        let live = sink.is_some();
        let p = Protocol::OpenAI;
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).unwrap();
        let mut builder = client_builder();
        if trust_fixture {
            builder =
                builder.add_root_certificate(reqwest::Certificate::from_der(cert.der()).unwrap());
        }
        let client = builder.build().unwrap();
        #[expect(
            deprecated,
            reason = "The loopback test server uses the same ring backend as reqwest 0.12; it does not require post-quantum suites."
        )]
        let tls = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
        )
        .unwrap();
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (tcp, _) = listener.accept().unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let conn = rustls::ServerConnection::new(Arc::new(tls)).unwrap();
            let mut stream = rustls::StreamOwned::new(conn, tcp);
            let mut data = vec![0; 4096];
            let n = stream.read(&mut data);
            if !trust_fixture {
                assert!(n.is_err() || matches!(n, Ok(0)));
                return;
            }
            let mut read = n.unwrap();
            while !data[..read].ends_with(b"{}") {
                let n = stream.read(&mut data[read..]).unwrap();
                assert!(n > 0);
                read += n;
            }
            let wire = String::from_utf8_lossy(&data[..read]).to_lowercase();
            assert!(wire.starts_with("post /v1/responses http/1.1"));
            assert!(wire.contains("authorization: bearer sk-proj-fixture-only"));
            if live {
                assert!(wire.contains("accept: text/event-stream"));
                let delta = json!({"type":"response.output_text.delta","delta":"hello"});
                let terminal = json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"hello"}]}],"usage":{"input_tokens":4,"output_tokens":1}}});
                let events = format!("data: {delta}\n\ndata: {terminal}\n\n");
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{events}",events.len()).unwrap();
                stream.flush().unwrap();
                return;
            }
            let text = if status == 200 {
                "ok"
            } else {
                "untrusted server diagnostic"
            };
            write!(stream,"HTTP/1.1 {status} Test\r\nConnection: close\r\nContent-Length: {}\r\nLocation: https://127.0.0.1:{port}/redirect\r\n\r\n{text}",text.len()).unwrap();
            stream.flush().unwrap();
        });
        let mut req = prepare(
            &client,
            p,
            "test",
            "sk-proj-fixture-only",
            b"{}".to_vec(),
            live,
        )
        .unwrap()
        .build()
        .unwrap();
        // Only the test changes the target. Real builds take no URL or trust override.
        *req.url_mut() = format!("https://127.0.0.1:{port}/v1/responses")
            .parse()
            .unwrap();
        let request = reqwest::RequestBuilder::from_parts(client, req);
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(transport::post(
                request,
                transport::Route::Api(p),
                sink,
                Some("sk-proj-fixture-only"),
                Duration::from_secs(10),
            ));
        server.join().unwrap();
        result
    }
    #[test]
    fn encrypted_stream_passes_public_text_and_a_single_terminal_response() {
        let (tx, rx) = std::sync::mpsc::channel();
        let sink: Sink = Arc::new(move |event| {
            if let Delta::Text(t) = event {
                tx.send(t.to_owned()).unwrap();
            }
        });
        let frame = exchange(200, true, Some(sink)).unwrap();
        let p = Protocol::OpenAI;
        let reply = decode(p, &p.direct("test").unwrap(), &frame).unwrap();
        assert_eq!(reply.result, "hello");
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["hello"]);
    }
    #[test]
    fn actual_https_checks_certificates_and_suppresses_redirects_and_body_errors() {
        assert!(exchange(200, false, None).is_err());
        assert_eq!(exchange(200, true, None).unwrap(), "ok");
        assert!(
            exchange(307, true, None)
                .unwrap_err()
                .contains("Redirect refused")
        );
        let message = exchange(401, true, None).unwrap_err();
        assert!(message.contains("401") && !message.contains("diagnostic"));
    }
}
