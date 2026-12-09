//! A fake Wayback Machine built on `wiremock`, shared by integration tests.

#![allow(dead_code, reason = "each test binary uses a different subset")]

use std::path::Path;

use wayback_machine_downloader::cli::Args;
use wayback_machine_downloader::config::Config;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Priority of the catch-all CDX mock; specific mocks use the default (5).
const FALLBACK_PRIORITY: u8 = 10;

/// A mock archive serving CDX pages and raw captures.
pub struct FakeArchive {
    pub server: MockServer,
}

impl FakeArchive {
    /// Starts a server whose CDX endpoint answers `[]` unless told otherwise.
    pub async fn start() -> Self {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/cdx/search/cdx"))
            .respond_with(ResponseTemplate::new(200).set_body_string("[]"))
            .with_priority(FALLBACK_PRIORITY)
            .mount(&server)
            .await;
        Self { server }
    }

    /// Serves `rows` (timestamp, original) for the CDX query on `url`.
    pub async fn index(&self, url: &str, page: Option<u32>, rows: &[(&str, &str)]) {
        let mut mock = Mock::given(method("GET"))
            .and(path("/cdx/search/cdx"))
            .and(query_param("url", url));
        if let Some(page) = page {
            mock = mock.and(query_param("page", page.to_string()));
        }
        mock.respond_with(ResponseTemplate::new(200).set_body_string(cdx_body(rows)))
            .mount(&self.server)
            .await;
    }

    /// Serves `body` with `status` for the raw capture of `original`.
    pub async fn capture(&self, timestamp: &str, original: &str, status: u16, body: &str) {
        Mock::given(method("GET"))
            .and(path(capture_path(timestamp, original)))
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&self.server)
            .await;
    }

    /// Number of requests received for the capture of `original`.
    pub async fn hits(&self, timestamp: &str, original: &str) -> usize {
        let wanted = capture_path(timestamp, original);
        let requests = self.server.received_requests().await.unwrap_or_default();
        requests
            .iter()
            .filter(|request| request.url.path() == wanted)
            .count()
    }

    /// CLI arguments pointing at this archive and writing into `directory`.
    pub fn args(&self, directory: &Path, extra: &[&str]) -> Vec<String> {
        let mut args = vec![
            "wayback_machine_downloader".to_owned(),
            "--archive-url".to_owned(),
            self.server.uri(),
            "--directory".to_owned(),
            directory.display().to_string(),
        ];
        args.extend(extra.iter().map(|arg| (*arg).to_owned()));
        args
    }

    /// A validated [`Config`] for this archive.
    pub fn config(&self, directory: &Path, extra: &[&str]) -> Config {
        let args = <Args as clap::Parser>::parse_from(self.args(directory, extra));
        Config::from_args(args).expect("valid test configuration")
    }
}

/// Path of a raw capture below the archive host.
pub fn capture_path(timestamp: &str, original: &str) -> String {
    format!("/web/{timestamp}id_/{original}")
}

/// A CDX JSON body with its header row.
pub fn cdx_body(rows: &[(&str, &str)]) -> String {
    let mut table = vec![vec!["timestamp".to_owned(), "original".to_owned()]];
    table.extend(
        rows.iter()
            .map(|(timestamp, original)| vec![(*timestamp).to_owned(), (*original).to_owned()]),
    );
    serde_json::to_string(&table).expect("serializable rows")
}
