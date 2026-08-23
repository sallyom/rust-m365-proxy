//! Standalone demo-only fake of the two Microsoft Graph calls this proxy is fenced to. Not used by
//! `cargo test` (the integration tests keep their own in-process mock in `tests/integration.rs`,
//! which asserts on what it receives) — this one is a real, independently runnable process to point
//! a real `proxy-m365-write` binary's `GRAPH_API_BASE` at, so a demo or a UI harness needs no
//! Microsoft tenant, no delegated consent, and no network. Every request it receives is logged to
//! stdout, including the `Authorization` header, so the demo can show that the *injected* Graph
//! token — never the caller's own inter-VM bearer — is what reaches "Graph".
//!
//! Two differences from the in-test fake, both required by the fact that this one is a process
//! rather than a test fixture:
//!
//! 1. **It refuses nothing and never panics.** The in-test fake `assert_eq!`s on the method, the
//!    authorization header, the path, the subject, and the empty send body. A `cargo run --example`
//!    binary that panics on an unexpected request is a harness that fails with a stack trace
//!    instead of a diagnosis, so each of those assertions is a logged line here naming what arrived
//!    and what the in-test fake expected. Refusal belongs to the real proxy (`src/lib.rs` answers
//!    401 for a bad bearer and 403 for any other shape); a mock that duplicated it would hide which
//!    component said no.
//! 2. **Identifiers and content are not fixed.** The in-test fake answers with the literal
//!    `draft-1` and expects the literal subject `Review me`. This one generates a message id per
//!    request and echoes the caller's own fields back, so a second scenario can drive it without
//!    editing it.
//!
//! ```bash
//! MOCK_LISTEN_ADDR=127.0.0.1:19094 cargo run --example mock_graph_server
//! # then, in the real proxy's environment:
//! GRAPH_API_BASE=http://127.0.0.1:19094 cargo run
//! ```
//!
//! | Variable | Default | Purpose |
//! |---|---|---|
//! | `MOCK_LISTEN_ADDR` | `127.0.0.1:19094` | Where the fake listens. |
//! | `MOCK_DRAFT_ID_PREFIX` | `draft` | Prefix of the generated message ids. Must stay inside the real proxy's send-id charset (alphanumeric and `-_.=%`). |
//! | `MOCK_EXPECTED_TOKEN` | `graph-placeholder` | The upstream token the in-test fake expects. A mismatch is logged, never refused. |

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;

const CREATE_PATH: &str = "/v1.0/me/messages";
const SEND_PREFIX: &str = "/v1.0/me/messages/";
const SEND_SUFFIX: &str = "/send";

struct MockState {
    draft_id_prefix: String,
    expected_token: String,
    next_message: AtomicU64,
}

impl MockState {
    fn next_message_id(&self) -> String {
        format!(
            "{}-{}",
            self.draft_id_prefix,
            self.next_message.fetch_add(1, Ordering::SeqCst)
        )
    }
}

/// Build a response without unwrapping. A demo process that panics while
/// building its own reply is a harness that fails with a stack trace instead of
/// a diagnosis.
fn response(status: StatusCode, body: &str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::copy_from_slice(body.as_bytes())));
    *response.status_mut() = status;
    if !body.is_empty()
        && let Ok(value) = hyper::header::HeaderValue::from_str("application/json")
    {
        response.headers_mut().insert("content-type", value);
    }
    response
}

/// The send path the real proxy is allowed to issue: `/v1.0/me/messages/{id}/send`.
fn send_draft_id(path: &str) -> Option<&str> {
    let id = path.strip_prefix(SEND_PREFIX)?.strip_suffix(SEND_SUFFIX)?;
    if id.is_empty() || id.contains('/') {
        return None;
    }
    Some(id)
}

/// Everything the in-test fake asserts, as a logged observation instead. Each
/// line names what arrived and what the fixture expected, so a harness failure
/// is read rather than debugged.
fn note_expectations(state: &MockState, method: &Method, path: &str, authorization: &str) {
    if method != Method::POST {
        println!(
            "[mock-graph][note] method is {method}; the in-test fake asserts POST — answering anyway"
        );
    }
    let expected_authorization = format!("Bearer {}", state.expected_token);
    if authorization != expected_authorization {
        println!(
            "[mock-graph][note] Authorization is {authorization:?}; the in-test fake asserts \
             {expected_authorization:?} — answering anyway"
        );
    }
    if path != CREATE_PATH && send_draft_id(path).is_none() {
        println!(
            "[mock-graph][note] path is {path:?}; the in-test fake asserts {CREATE_PATH:?} or \
             {SEND_PREFIX}{{id}}{SEND_SUFFIX}"
        );
    }
}

async fn handle(
    state: Arc<MockState>,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let authorization = request
        .headers()
        .get(hyper::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("<none>")
        .to_string();
    let bytes = request
        .into_body()
        .collect()
        .await
        .map(|collected| collected.to_bytes())
        .unwrap_or_default();

    println!("[mock-graph] {method} {path}  Authorization: {authorization}");
    note_expectations(&state, &method, &path, &authorization);

    if let Some(send_id) = send_draft_id(&path) {
        if !bytes.is_empty() {
            println!(
                "[mock-graph][note] send body is {} bytes; the in-test fake asserts an empty body \
                 — answering anyway",
                bytes.len()
            );
        }
        println!("[mock-graph]   -> sent message {send_id}");
        return Ok(response(StatusCode::ACCEPTED, ""));
    }

    if path != CREATE_PATH {
        println!(
            "[mock-graph][unexpected] {method} {path} — this fake answers only \
             POST {CREATE_PATH} and POST {SEND_PREFIX}{{id}}{SEND_SUFFIX}"
        );
        return Ok(response(StatusCode::NOT_FOUND, "unexpected mock route"));
    }

    // Echo the caller's own draft back with a generated id, rather than the
    // in-test fake's fixed `{"id":"draft-1","isDraft":true}`. The real proxy
    // reads `id`; a harness reading the rest sees what it actually sent.
    let mut created = match serde_json::from_slice::<serde_json::Value>(&bytes) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => {
            println!(
                "[mock-graph][note] create body is not a JSON object; the in-test fake asserts a \
                 draft with a subject — answering with an empty draft"
            );
            serde_json::Map::new()
        }
    };
    if created.contains_key("attachments") {
        println!(
            "[mock-graph][note] create body carries attachments; the in-test fake asserts none"
        );
    }
    let message_id = state.next_message_id();
    created.insert(
        "id".to_string(),
        serde_json::Value::String(message_id.clone()),
    );
    created.insert("isDraft".to_string(), serde_json::Value::Bool(true));
    let subject = created
        .get("subject")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("<none>");
    println!("[mock-graph]   -> created message {message_id} with subject {subject:?}");

    Ok(response(
        StatusCode::CREATED,
        &serde_json::Value::Object(created).to_string(),
    ))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let addr = std::env::var("MOCK_LISTEN_ADDR").unwrap_or_else(|_| "127.0.0.1:19094".to_string());
    let state = Arc::new(MockState {
        draft_id_prefix: std::env::var("MOCK_DRAFT_ID_PREFIX")
            .unwrap_or_else(|_| "draft".to_string()),
        expected_token: std::env::var("MOCK_EXPECTED_TOKEN")
            .unwrap_or_else(|_| "graph-placeholder".to_string()),
        next_message: AtomicU64::new(1),
    });

    let listener = TcpListener::bind(&addr).await?;
    println!(
        "[mock-graph] listening on http://{addr} (fake Microsoft Graph mail API for demos and the \
         Desk harness — not real Graph). Point GRAPH_API_BASE at it."
    );

    loop {
        let (stream, _) = listener.accept().await?;
        let io = TokioIo::new(stream);
        let state = Arc::clone(&state);
        tokio::spawn(async move {
            let service = service_fn(move |request| handle(Arc::clone(&state), request));
            if let Err(error) = http1::Builder::new().serve_connection(io, service).await {
                eprintln!("[mock-graph][ERROR] connection error: {error}");
            }
        });
    }
}
