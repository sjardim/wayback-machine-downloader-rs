//! When and how long to wait before retrying a request.

use std::time::Duration;

use reqwest::header::RETRY_AFTER;
use reqwest::{Response, StatusCode};

/// Upper bound for a single wait, whatever the server asks for.
pub const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// Which responses deserve another attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryOn {
    /// Network errors, `429` and every `5xx` (the archive is struggling).
    TransientStatus,
    /// Network errors and `429` only. Used with `--all`, where a `5xx` is
    /// usually the archived response itself and retrying cannot change it.
    RateLimitOnly,
}

impl RetryOn {
    /// Returns `true` when `outcome` should be retried under this policy.
    #[must_use]
    pub fn should_retry(self, outcome: &reqwest::Result<Response>) -> bool {
        match outcome {
            Ok(response) => self.retries_status(response.status()),
            Err(error) => !error.is_builder(),
        }
    }

    fn retries_status(self, status: StatusCode) -> bool {
        status == StatusCode::TOO_MANY_REQUESTS
            || (self == Self::TransientStatus && status.is_server_error())
    }
}

/// Exponential backoff: `base`, then doubled for each further attempt.
#[must_use]
pub fn backoff(base: Duration, attempt: u32) -> Duration {
    let factor = 2_u32.saturating_pow(attempt.saturating_sub(1));
    base.saturating_mul(factor).min(MAX_BACKOFF)
}

/// The delay a `Retry-After: <seconds>` header asks for, capped.
///
/// The HTTP date form is ignored; backoff applies instead.
#[must_use]
pub fn retry_after(response: &Response) -> Option<Duration> {
    let seconds: u64 = response
        .headers()
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds).min(MAX_BACKOFF))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: u16, retry_after: Option<&str>) -> Response {
        let mut builder = ::http::Response::builder().status(status);
        if let Some(value) = retry_after {
            builder = builder.header(RETRY_AFTER, value);
        }
        Response::from(builder.body(Vec::<u8>::new()).expect("valid response"))
    }

    #[test]
    fn transient_policy_retries_server_errors_and_429() {
        assert!(RetryOn::TransientStatus.should_retry(&Ok(response(503, None))));
        assert!(RetryOn::TransientStatus.should_retry(&Ok(response(429, None))));
        assert!(!RetryOn::TransientStatus.should_retry(&Ok(response(404, None))));
    }

    #[test]
    fn rate_limit_policy_keeps_server_errors() {
        assert!(!RetryOn::RateLimitOnly.should_retry(&Ok(response(500, None))));
        assert!(RetryOn::RateLimitOnly.should_retry(&Ok(response(429, None))));
    }

    #[test]
    fn backoff_doubles_and_is_capped() {
        let base = Duration::from_secs(1);
        assert_eq!(backoff(base, 1), Duration::from_secs(1));
        assert_eq!(backoff(base, 3), Duration::from_secs(4));
        assert_eq!(backoff(base, 20), MAX_BACKOFF);
    }

    #[test]
    fn retry_after_seconds_are_honored_and_capped() {
        assert_eq!(
            retry_after(&response(429, Some("2"))),
            Some(Duration::from_secs(2))
        );
        assert_eq!(retry_after(&response(429, Some("3600"))), Some(MAX_BACKOFF));
        assert_eq!(
            retry_after(&response(429, Some("Wed, 21 Oct 2026 07:28:00 GMT"))),
            None
        );
        assert_eq!(retry_after(&response(429, None)), None);
    }
}
