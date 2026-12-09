//! Tests against the real Wayback Machine, ported from the Ruby suite.
//!
//! Ignored by default because they need network access and the archive's
//! data can change. Run with `cargo test --test live -- --ignored`.

use std::sync::Arc;

use clap::Parser;
use tempfile::TempDir;
use wayback_machine_downloader::app::{self, collect_files};
use wayback_machine_downloader::cli::Args;
use wayback_machine_downloader::config::Config;
use wayback_machine_downloader::file_list::FileEntry;
use wayback_machine_downloader::http::HttpClient;

const SITE: &str = "http://www.onlyfreegames.net";

fn config(extra: &[&str]) -> Config {
    let args = std::iter::once("wmd")
        .chain(extra.iter().copied())
        .chain([SITE]);
    Config::from_args(Args::parse_from(args)).expect("valid configuration")
}

async fn files(extra: &[&str]) -> Vec<FileEntry> {
    let config = config(extra);
    let http = Arc::new(HttpClient::new(config.http.clone()).expect("client"));
    collect_files(&http, &config)
        .await
        .expect("CDX index reachable")
}

#[tokio::test]
#[ignore = "needs network access to web.archive.org"]
async fn whole_site_has_many_files() {
    assert!(files(&[]).await.len() > 1);
}

#[tokio::test]
#[ignore = "needs network access to web.archive.org"]
async fn exact_url_has_one_file() {
    assert_eq!(files(&["-e"]).await.len(), 1);
}

#[tokio::test]
#[ignore = "needs network access to web.archive.org"]
async fn only_filter_without_matches_is_empty() {
    assert!(files(&["-o", "abc123"]).await.is_empty());
}

#[tokio::test]
#[ignore = "needs network access to web.archive.org"]
async fn to_timestamp_excludes_later_captures() {
    let early = files(&["-t", "20050716231334"]).await;
    assert!(
        early
            .iter()
            .all(|file| file.timestamp.as_str() <= "20050716231334")
    );
}

#[tokio::test]
#[ignore = "needs network access to web.archive.org"]
async fn downloads_linux_page() {
    let root = TempDir::new().expect("temp dir");
    let directory = root.path().display().to_string();
    app::run(config(&["-d", &directory, "-o", "linux.htm"]))
        .await
        .expect("run succeeds");
    let page = std::fs::read(root.path().join("linux.htm")).expect("downloaded");
    assert!(String::from_utf8_lossy(&page).contains("Linux Games"));
}
