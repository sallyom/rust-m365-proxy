pub mod config;
pub mod fence;
pub mod proxy;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use config::Config;
use fence::Decision;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::{Method, Request, Response, StatusCode};
use openssl::sha::sha256;

pub type HttpsClient = reqwest::Client;

pub struct AppState {
    pub config: Config,
    pub client: HttpsClient,
}

impl AppState {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            client: reqwest::Client::builder()
                .use_native_tls()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("failed to initialize native TLS client"),
        }
    }
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();
    let max_len = left.len().max(right.len());
    for index in 0..max_len {
        difference |= usize::from(
            left.get(index).copied().unwrap_or(0) ^ right.get(index).copied().unwrap_or(0),
        );
    }
    difference == 0
}

fn authenticated(request: &Request<Incoming>, expected: &[u8; 32]) -> bool {
    let headers = request.headers();
    let raw = headers
        .get("x-m365-read-bearer")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_string())
        .or_else(|| {
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| {
                    value
                        .strip_prefix("Bearer ")
                        .or_else(|| value.strip_prefix("bearer "))
                })
                .map(|value| value.trim().to_string())
        });
    let Some(token) = raw else {
        return false;
    };
    !token.is_empty() && constant_time_eq(&sha256(token.as_bytes()), expected)
}

fn log_denial(method: &Method, path: &str, reason: &str) {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    eprintln!("[DENY] ts={timestamp} method={method} path={path} reason=\"{reason}\"");
}

fn response(status: StatusCode, message: &'static str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "text/plain")
        .body(Full::new(Bytes::from_static(message.as_bytes())))
        .expect("static response")
}

pub async fn handle(
    state: Arc<AppState>,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, std::convert::Infallible> {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    if !authenticated(&request, &state.config.inter_vm_bearer_sha256) {
        log_denial(&method, &path, "invalid inter-VM bearer");
        return Ok(response(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    if let Decision::Deny(reason) = fence::check(&method, &path) {
        log_denial(&method, &path, reason);
        return Ok(response(StatusCode::FORBIDDEN, "forbidden"));
    }

    let upstream = match proxy::forward(
        &state.client,
        &state.config.graph_api_base,
        &state.config.graph_access_token_placeholder,
        request,
    )
    .await
    {
        Ok(upstream) => upstream,
        Err(error) => {
            eprintln!("[ERROR] {error}");
            return Ok(response(StatusCode::BAD_GATEWAY, "upstream request failed"));
        }
    };
    let status = upstream.status();
    let headers = upstream.headers().clone();
    let body = match upstream.bytes().await {
        Ok(body) => body,
        Err(_) => {
            return Ok(response(
                StatusCode::BAD_GATEWAY,
                "upstream body read failed",
            ));
        }
    };
    let mut builder = Response::builder().status(status);
    for (name, value) in headers.iter() {
        if !matches!(
            name.as_str(),
            "connection" | "transfer-encoding" | "content-length" | "keep-alive"
        ) {
            builder = builder.header(name, value);
        }
    }
    Ok(builder
        .body(Full::new(body))
        .unwrap_or_else(|_| response(StatusCode::BAD_GATEWAY, "response build failed")))
}
