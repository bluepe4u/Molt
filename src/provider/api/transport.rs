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
}

pub(super) fn gateway(
    g: Gateway,
    id: &str,
    body: Vec<u8>,
    stop: &AtomicBool,
    sink: Option<Sink>,
    limits: Limits,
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
    execute(request, Route::Api(g.protocol), stop, sink, None, limits)
}

#[derive(Clone, Copy)]
pub(super) enum Route {
    Api(Protocol),
    ChatGPT,
}
impl Route {
    fn error(self, status: u16) -> String {
        match self {
            Self::ChatGPT => {
                let hint = match status {
                    401 => "Sign out and reconnect in Settings → Models → ChatGPT plan.",
                    403 => "Check plan permissions and list the models available to this account.",
                    429 => "Check your ChatGPT usage limits and credits.",
                    300..=399 => "Redirect refused.",
                    _ => "Check plan model availability and request limits.",
                };
                format!("ChatGPT plan returned HTTP {status}. {hint} No retry or API-key fallback.")
            }
            Self::Api(_) => {
                let hint = match status {
                    401 | 403 => "Check authentication and model access.",
                    429 => "Check API quota or rate limits.",
                    300..=399 => "Redirect refused.",
                    _ => "Check the model, request limits and provider availability.",
                };
                format!("API returned HTTP {status}. {hint} No retry made.")
            }
        }
    }
}
pub(super) fn execute(
    request: RequestBuilder,
    route: Route,
    stop: &AtomicBool,
    sink: Option<Sink>,
    key: Option<&str>,
    limits: Limits,
) -> Result<String, String> {
    execute_remaining(request, route, stop, sink, key, limits, Duration::ZERO)
}

pub(super) fn execute_remaining(
    request: RequestBuilder,
    route: Route,
    stop: &AtomicBool,
    sink: Option<Sink>,
    key: Option<&str>,
    limits: Limits,
    elapsed: Duration,
) -> Result<String, String> {
    const EXPIRED: &str = "API total time limit reached. No retry made.";
    let remaining = Duration::from_secs(limits.inference_total_s).saturating_sub(elapsed);
    if remaining.is_zero() {
        return Err(EXPIRED.into());
    }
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
        // Dropping the losing future closes this one-shot exchange. Neither
        // activity nor a preview can extend the absolute deadline.
        tokio::select! {
            biased;
            _ = cancel => Err("Stopped".into()),
            _ = tokio::time::sleep(remaining) => Err(EXPIRED.into()),
            text = post(request, route, sink, key, Duration::from_secs(limits.inference_idle_s)) => text,
        }
    });
    rt.shutdown_background();
    result
}

pub(super) async fn post(
    mut request: RequestBuilder,
    route: Route,
    sink: Option<Sink>,
    key: Option<&str>,
    idle: Duration,
) -> Result<String, String> {
    const STALLED: &str = "API idle time limit reached. No retry made.";
    let plan = matches!(route, Route::ChatGPT);
    if plan {
        request = request.header("accept", "text/event-stream");
    } else if sink.is_some() {
        request = request.header("accept", "text/event-stream, application/json");
    }
    let mut reply = tokio::time::timeout(idle, request.send())
        .await
        .map_err(|_| STALLED)?
        .map_err(|_| "API connection failed or timed out. No retry made.")?;
    let status = reply.status().as_u16();
    if status != 200 {
        return Err(route.error(status));
    }
    let p = match route {
        Route::Api(p) => p,
        Route::ChatGPT => Protocol::OpenAI,
    };
    let mime = reply
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim();
    // The plan always requests SSE. Some responses omit or mislabel the
    // media type. Validate the actual event stream, never a raw JSON fallback.
    let text = if plan || mime.eq_ignore_ascii_case("text/event-stream") {
        let label = [
            "text/event-stream",
            "application/json",
            "text/plain",
            "application/octet-stream",
            "text/html",
        ]
        .into_iter()
        .find(|known| mime.eq_ignore_ascii_case(known))
        .unwrap_or(if mime.is_empty() { "missing" } else { "other" });
        let failure = |reason: &str| {
            if plan {
                format!(
                    "ChatGPT plan HTTP 200 (Content-Type: {label}): {reason}. No retry or API-key fallback."
                )
            } else {
                INVALID.into()
            }
        };
        let sink = sink.ok_or(INVALID)?;
        let mut stream = if plan {
            sse::Stream::plan(sink, key)
        } else {
            sse::Stream::new(p, sink, key)
        };
        while let Some(chunk) = tokio::time::timeout(idle, reply.chunk())
            .await
            .map_err(|_| STALLED)?
            .map_err(|_| failure("stream interrupted"))?
        {
            stream.push(&chunk).map_err(|e| {
                if e == INVALID {
                    failure(&format!(
                        "invalid Responses stream ({})",
                        stream.diagnostic()
                    ))
                } else {
                    failure(&e)
                }
            })?;
        }
        stream
            .finish()
            .map_err(|_| failure("missing or incomplete response.completed event"))?
    } else {
        // A gateway can answer the very same POST with a complete JSON response.
        if sink.is_some() && !mime.eq_ignore_ascii_case("application/json") {
            return Err(INVALID.into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = tokio::time::timeout(idle, reply.chunk())
            .await
            .map_err(|_| STALLED)?
            .map_err(|_| INVALID)?
        {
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
