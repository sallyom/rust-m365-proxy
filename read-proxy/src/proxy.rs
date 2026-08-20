use hyper::Request;
use hyper::body::Incoming;

#[derive(Debug)]
pub struct ProxyError(pub String);

impl std::fmt::Display for ProxyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl std::error::Error for ProxyError {}

pub async fn forward(
    client: &reqwest::Client,
    base_url: &str,
    access_token_placeholder: &str,
    incoming: Request<Incoming>,
) -> Result<reqwest::Response, ProxyError> {
    let path_and_query = incoming
        .uri()
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or("/");
    let mut request = client
        .request(
            incoming.method().clone(),
            format!("{base_url}{path_and_query}"),
        )
        .bearer_auth(access_token_placeholder);

    for name in ["accept", "prefer", "consistencylevel"] {
        if let Some(value) = incoming.headers().get(name) {
            request = request.header(name, value);
        }
    }

    request
        .send()
        .await
        .map_err(|error| ProxyError(format!("upstream request failed: {error:#}")))
}
