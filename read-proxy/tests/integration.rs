use std::convert::Infallible;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use openssl::sha::sha256;
use proxy_m365::config::Config;
use proxy_m365::{AppState, handle};
use tokio::net::TcpListener;

async fn mock_graph() -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let service = service_fn(|request: Request<Incoming>| async move {
                    let authorized = request
                        .headers()
                        .get("authorization")
                        .and_then(|value| value.to_str().ok())
                        == Some("Bearer graph-placeholder");
                    let prefer_preserved = request.headers().get("prefer").is_some();
                    let status = if authorized {
                        StatusCode::OK
                    } else {
                        StatusCode::UNAUTHORIZED
                    };
                    let body =
                        serde_json::json!({"authorized": authorized, "prefer": prefer_preserved})
                            .to_string();
                    Ok::<_, Infallible>(
                        Response::builder()
                            .status(status)
                            .body(Full::new(Bytes::from(body)))
                            .unwrap(),
                    )
                });
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    address
}

async fn proxy(graph: std::net::SocketAddr) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(AppState::new(Config {
        inter_vm_bearer_sha256: sha256(b"inter-vm-token"),
        graph_access_token_placeholder: "graph-placeholder".into(),
        listen_addr: "127.0.0.1:0".into(),
        graph_api_base: format!("http://{graph}"),
    }));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let state = Arc::clone(&state);
            tokio::spawn(async move {
                let service = service_fn(move |request| handle(Arc::clone(&state), request));
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    address
}

#[tokio::test]
async fn replaces_bearer_preserves_prefer_and_forwards_read() {
    let address = proxy(mock_graph().await).await;
    let response = reqwest::Client::new()
        .get(format!("http://{address}/v1.0/me/events?$top=10"))
        .header("authorization", "Bearer inter-vm-token")
        .header("prefer", "outlook.timezone=UTC")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.unwrap();
    assert!(body.contains("\"authorized\":true"));
    assert!(body.contains("\"prefer\":true"));
}

#[tokio::test]
async fn rejects_missing_bearer_and_writes() {
    let address = proxy(mock_graph().await).await;
    let client = reqwest::Client::new();
    assert_eq!(
        client
            .get(format!("http://{address}/v1.0/me/messages"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .post(format!("http://{address}/v1.0/me/sendMail"))
            .header("authorization", "Bearer inter-vm-token")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    // The retired custom header and malformed Authorization shapes are refusals: the token
    // rides Authorization: Bearer and nowhere else.
    assert_eq!(
        client
            .get(format!("http://{address}/v1.0/me/messages"))
            .header("x-m365-read-bearer", "inter-vm-token")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED,
        "retired header"
    );
    for value in [
        "bearer inter-vm-token".to_string(),
        "Bearer".to_string(),
        "Bearer ".to_string(),
        format!("Bearer {}", "a".repeat(513)),
    ] {
        assert_eq!(
            client
                .get(format!("http://{address}/v1.0/me/messages"))
                .header("authorization", value.clone())
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED,
            "authorization value {value:?}"
        );
    }
}
