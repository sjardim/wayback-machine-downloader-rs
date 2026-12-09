//! HTTP client with retries, exponential backoff and optional rate limiting.

use std::future::Future;
use std::time::Duration;

use reqwest::Response;
use reqwest::header::{ACCEPT_ENCODING, HeaderValue};
use tracing::debug;
use url::Url;

use crate::rate_limit::RateLimiter;
use crate::retry::{RetryOn, backoff, retry_after};
use crate::{Error, Result};

/// Default for `--timeout`, in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
/// Default for `--retries`.
pub const DEFAULT_RETRIES: u32 = 3;
/// Delay before the first retry.
const DEFAULT_RETRY_BASE_DELAY: Duration = Duration::from_secs(1);
/// Sent with every request so the archive can identify this client.
const USER_AGENT: &str = concat!("wayback-machine-downloader-rs/", env!("CARGO_PKG_VERSION"));

/// Network settings.
#[derive(Debug, Clone)]
pub struct HttpConfig {
    /// Limit for connecting, and for each wait between received data.
    /// Large files may take longer in total, as long as data keeps flowing.
    pub timeout: Duration,
    /// Extra attempts after a retryable failure.
    pub retries: u32,
    /// Delay before the first retry; doubled for each further retry.
    pub retry_base_delay: Duration,
    /// Maximum request rate; `None` means unlimited.
    pub requests_per_second: Option<f64>,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            retries: DEFAULT_RETRIES,
            retry_base_delay: DEFAULT_RETRY_BASE_DELAY,
            requests_per_second: None,
        }
    }
}

/// A `reqwest` client that retries transient failures.
#[derive(Debug)]
pub struct HttpClient {
    client: reqwest::Client,
    config: HttpConfig,
    limiter: Option<RateLimiter>,
}

impl HttpClient {
    /// Builds a client from `config`.
    ///
    /// # Errors
    /// Returns [`Error::ClientSetup`] when the TLS backend cannot start.
    pub fn new(config: HttpConfig) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(config.timeout)
            .read_timeout(config.timeout)
            .build()
            .map_err(|source| Error::ClientSetup(Box::new(source)))?;
        let limiter = config.requests_per_second.map(RateLimiter::new);
        Ok(Self {
            client,
            config,
            limiter,
        })
    }

    /// Sends a GET request, retrying network errors, `429` and `5xx`.
    ///
    /// # Errors
    /// Returns [`Error::Http`] when every attempt failed at the network level.
    pub async fn get(&self, url: &Url) -> Result<Response> {
        self.get_with(url, RetryOn::TransientStatus).await
    }

    /// Sends a GET request, retrying what `policy` allows.
    ///
    /// The last response is returned whatever its status, so callers can
    /// still read error bodies.
    ///
    /// # Errors
    /// Returns [`Error::Http`] when every attempt failed at the network level.
    pub async fn get_with(&self, url: &Url, policy: RetryOn) -> Result<Response> {
        let mut attempt = 0;
        loop {
            let outcome = self.send_once(url).await;
            if attempt >= self.config.retries || !policy.should_retry(&outcome) {
                return outcome.map_err(|source| Error::http(url, source));
            }
            attempt += 1;
            let hint = outcome.as_ref().ok().and_then(retry_after);
            self.pause(url, attempt, hint).await;
        }
    }

    /// Runs `operation` (a request plus reading its body) and runs it again
    /// when the body read fails, up to the configured number of retries.
    ///
    /// # Errors
    /// Returns the last error of `operation`.
    pub async fn with_body_retries<T, F, Fut>(&self, url: &Url, mut operation: F) -> Result<T>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let mut attempt = 0;
        loop {
            match operation().await {
                Err(error) if error.is_body_failure() && attempt < self.config.retries => {
                    attempt += 1;
                    self.pause(url, attempt, None).await;
                }
                outcome => return outcome,
            }
        }
    }

    async fn send_once(&self, url: &Url) -> reqwest::Result<Response> {
        if let Some(limiter) = &self.limiter {
            limiter.wait().await;
        }
        self.client
            .get(url.clone())
            // The archive must send bytes exactly as captured.
            .header(ACCEPT_ENCODING, HeaderValue::from_static("identity"))
            .send()
            .await
    }

    async fn pause(&self, url: &Url, attempt: u32, hint: Option<Duration>) {
        let delay = hint.unwrap_or_else(|| backoff(self.config.retry_base_delay, attempt));
        debug!("retrying {url} in {delay:?} (attempt {attempt})");
        tokio::time::sleep(delay).await;
    }
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn client(retries: u32) -> HttpClient {
        HttpClient::new(HttpConfig {
            retries,
            retry_base_delay: Duration::from_millis(1),
            ..HttpConfig::default()
        })
        .expect("client builds")
    }

    async fn respond(server: &MockServer, status: u16, times: u64) {
        Mock::given(method("GET"))
            .and(path("/x"))
            .respond_with(ResponseTemplate::new(status))
            .up_to_n_times(times)
            .mount(server)
            .await;
    }

    fn url(server: &MockServer) -> Url {
        Url::parse(&format!("{}/x", server.uri())).expect("valid url")
    }

    async fn request_count(server: &MockServer) -> usize {
        server.received_requests().await.expect("recorded").len()
    }

    #[tokio::test]
    async fn retries_server_errors_until_success() {
        let server = MockServer::start().await;
        respond(&server, 503, 2).await;
        respond(&server, 200, 1).await;
        let response = client(3).get(&url(&server)).await.expect("succeeds");
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn returns_last_error_response_when_retries_run_out() {
        let server = MockServer::start().await;
        respond(&server, 503, 5).await;
        let response = client(1).get(&url(&server)).await.expect("response");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(request_count(&server).await, 2);
    }

    #[tokio::test]
    async fn does_not_retry_client_errors() {
        let server = MockServer::start().await;
        respond(&server, 404, 5).await;
        let response = client(3).get(&url(&server)).await.expect("response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(request_count(&server).await, 1);
    }

    #[tokio::test]
    async fn rate_limit_policy_does_not_retry_server_errors() {
        let server = MockServer::start().await;
        respond(&server, 500, 5).await;
        let response = client(3)
            .get_with(&url(&server), RetryOn::RateLimitOnly)
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(request_count(&server).await, 1);
    }

    #[tokio::test]
    async fn network_failure_is_an_error() {
        let unreachable = Url::parse("http://127.0.0.1:9/x").expect("valid url");
        let error = client(0).get(&unreachable).await.unwrap_err();
        assert!(matches!(error, Error::Http { .. }));
    }

    #[tokio::test]
    async fn asks_for_identity_encoding() {
        let server = MockServer::start().await;
        Mock::given(header("accept-encoding", "identity"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let response = client(0).get(&url(&server)).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn body_failures_are_retried() {
        let target = Url::parse("http://a.com/x").expect("valid url");
        let mut calls = 0;
        let outcome = client(2)
            .with_body_retries(&target, || {
                calls += 1;
                let result = if calls < 3 {
                    Err(Error::Body {
                        url: "x".into(),
                        source: "reset".into(),
                    })
                } else {
                    Ok(calls)
                };
                async move { result }
            })
            .await;
        assert_eq!(outcome.expect("third attempt succeeds"), 3);
    }

    #[tokio::test]
    async fn other_failures_are_not_retried_as_body_failures() {
        let target = Url::parse("http://a.com/x").expect("valid url");
        let mut calls = 0;
        let outcome: Result<()> = client(2)
            .with_body_retries(&target, || {
                calls += 1;
                async { Err(Error::UnsafePath("x".into())) }
            })
            .await;
        assert!(outcome.is_err());
        assert_eq!(calls, 1);
    }
}
