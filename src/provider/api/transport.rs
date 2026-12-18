//! One HTTP exchange; no redirects, proxies, retries or implicit route changes.
use super::*;
use reqwest::{Client, RequestBuilder};
use std::sync::atomic::Ordering;

pub(super) fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(300))
}

pub(super) fn gateway(
    g: Gateway,
    id: &str,
    body: Vec<u8>,
    stop: &AtomicBool,
    sink: Option<Sink>,
) -> Result<String, String> {
    let path = if sink.is_some() {
        g.protocol.stream_path(id)
    } else {
        g.protocol.path(id)
    };
    let client = client_builder()
        .https_only(false)
        .build()
        .map_err(|_| "Cannot start local API client.")?;
    let mut request = client
        .post(format!("http://127.0.0.1:{}{path}", g.port))
        .header("content-type", "application/json")
        .body(body);
    if g.protocol == Protocol::Anthropic {
        request = request.header("anthropic-version", "2023-06-01");
    }
    execute(request, g.protocol, stop, sink, None)
}

pub(super) fn execute(
    request: RequestBuilder,
    p: Protocol,
    stop: &AtomicBool,
    sink: Option<Sink>,
    key: Option<&str>,
) -> Result<String, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start API worker.")?;
    let result = rt.block_on(async {
        let cancel = async {
            while !stop.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::select! {biased; _=cancel=>Err("Stopped".into()),text=post(request,p,sink,key)=>text}
    });
    rt.shutdown_background();
    result
}

pub(super) async fn post(
    mut request: RequestBuilder,
    p: Protocol,
    sink: Option<Sink>,
    key: Option<&str>,
) -> Result<String, String> {
    if sink.is_some() {
        request = request.header("accept", "text/event-stream, application/json");
    }
    let mut reply = request
        .send()
        .await
        .map_err(|_| "API connection failed or timed out. No retry made.")?;
    let status = reply.status().as_u16();
    if status != 200 {
        let hint = match status {
            401 | 403 => "Check authentication and model access.",
            429 => "Check API quota or rate limits.",
            300..=399 => "Redirect refused.",
            _ => "Check the model, request limits and provider availability.",
        };
        return Err(format!("API returned HTTP {status}. {hint} No retry made."));
    }
    let mime = reply
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim();
    let text = if mime.eq_ignore_ascii_case("text/event-stream") {
        let mut stream = sse::Stream::new(p, sink.ok_or(INVALID)?, key);
        while let Some(chunk) = reply.chunk().await.map_err(|_| INVALID)? {
            stream.push(&chunk)?;
        }
        stream.finish()?
    } else {
        // A gateway can answer the very same POST with a complete JSON response.
        if sink.is_some() && !mime.eq_ignore_ascii_case("application/json") {
            return Err(INVALID.into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = reply.chunk().await.map_err(|_| INVALID)? {
            if bytes.len() + chunk.len() > 1_048_576 {
                return Err(INVALID.into());
            }
            bytes.extend_from_slice(&chunk);
        }
        String::from_utf8(bytes).map_err(|_| INVALID)?
    };
    if key.is_some_and(|secret| text.contains(secret)) {
        return Err(INVALID.into());
    }
    Ok(text)
}
