//! Domain error type shared by every module.

use std::path::PathBuf;

/// Errors produced while listing or downloading archived files.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A `/regex/` filter could not be compiled.
    #[error("invalid filter regex `{pattern}`: {source}")]
    InvalidFilter {
        /// The raw filter as given on the command line.
        pattern: String,
        /// The underlying regex compilation error.
        #[source]
        source: Box<regex::Error>,
    },
    /// An archived path contains `.` or `..` and would escape the backup root.
    #[error("refusing unsafe path `{0}`")]
    UnsafePath(String),
    /// A URL given on the command line or built from archive data is invalid.
    #[error("invalid URL `{url}`: {source}")]
    InvalidUrl {
        /// The offending URL text.
        url: String,
        /// The parse error.
        #[source]
        source: url::ParseError,
    },
    /// The HTTP client could not be configured.
    #[error("could not set up the HTTP client: {0}")]
    ClientSetup(#[source] Box<reqwest::Error>),
    /// A network level failure (DNS, TLS, timeout, broken body).
    #[error("request to {url} failed: {source}")]
    Http {
        /// The requested URL.
        url: String,
        /// The underlying client error.
        #[source]
        source: Box<reqwest::Error>,
    },
    /// The connection broke or timed out while reading a response body.
    #[error("reading the response from {url} failed: {source}")]
    Body {
        /// The requested URL.
        url: String,
        /// The underlying failure.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// A CDX index page was not the expected JSON table.
    #[error("unreadable CDX index page {url}: {source}")]
    InvalidIndex {
        /// The requested index URL.
        url: String,
        /// The JSON error.
        #[source]
        source: serde_json::Error,
    },
    /// The server answered with a non success status code.
    #[error("unexpected HTTP status {status} from {url}")]
    Status {
        /// The requested URL.
        url: String,
        /// The HTTP status code.
        status: u16,
    },
    /// A filesystem operation failed.
    #[error("I/O error at {path}: {source}")]
    Io {
        /// The path being read or written.
        path: PathBuf,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// Convenience alias used throughout the crate.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Wraps an [`std::io::Error`] with the path that caused it.
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// Wraps a [`reqwest::Error`] with the URL that was requested.
    pub fn http(url: &impl std::fmt::Display, source: reqwest::Error) -> Self {
        Self::Http {
            url: url.to_string(),
            source: Box::new(source),
        }
    }

    /// Wraps a failure that happened while reading a response body.
    pub fn body(url: &impl std::fmt::Display, source: reqwest::Error) -> Self {
        Self::Body {
            url: url.to_string(),
            source: Box::new(source),
        }
    }

    /// Returns `true` for errors that a fresh request may cure.
    #[must_use]
    pub fn is_body_failure(&self) -> bool {
        matches!(self, Self::Body { .. })
    }

    /// Parses `text` as a URL, attaching the text to any error.
    ///
    /// # Errors
    /// Returns [`Error::InvalidUrl`] when `text` is not an absolute URL.
    pub fn parse_url(text: &str) -> Result<url::Url> {
        url::Url::parse(text).map_err(|source| Self::InvalidUrl {
            url: text.to_owned(),
            source,
        })
    }
}
