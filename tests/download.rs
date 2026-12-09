//! End to end download scenarios against a fake archive.

mod common;

use std::fs;
use std::path::Path;

use common::FakeArchive;
use tempfile::TempDir;
use wayback_machine_downloader::app;

const SITE: &str = "http://a.com";
const WILDCARD: &str = "http://a.com/*";

async fn site_with(rows: &[(&str, &str)]) -> FakeArchive {
    let archive = FakeArchive::start().await;
    archive.index(SITE, None, &[]).await;
    archive.index(WILDCARD, Some(0), rows).await;
    archive
}

async fn run(archive: &FakeArchive, root: &Path, extra: &[&str]) {
    app::run(archive.config(root, extra))
        .await
        .expect("run succeeds");
}

fn read(root: &Path, relative: &str) -> String {
    fs::read_to_string(root.join(relative)).unwrap_or_else(|error| panic!("{relative}: {error}"))
}

#[tokio::test]
async fn downloads_latest_capture_of_each_file() {
    let archive = site_with(&[
        ("2005", "http://a.com/"),
        ("2005", "http://a.com/x.html"),
        ("2009", "http://a.com:80/x.html"),
        ("2006", "http://a.com/css/site.css"),
    ])
    .await;
    archive.capture("2005", "http://a.com/", 200, "home").await;
    archive
        .capture("2009", "http://a.com:80/x.html", 200, "new")
        .await;
    archive
        .capture("2006", "http://a.com/css/site.css", 200, "body{}")
        .await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &[SITE]).await;
    assert_eq!(read(root.path(), "index.html"), "home");
    assert_eq!(read(root.path(), "x.html"), "new");
    assert_eq!(read(root.path(), "css/site.css"), "body{}");
    assert_eq!(archive.hits("2005", "http://a.com/x.html").await, 0);
}

#[tokio::test]
async fn all_timestamps_keeps_every_capture() {
    let archive = site_with(&[
        ("2005", "http://a.com/x.html"),
        ("2009", "http://a.com/x.html"),
    ])
    .await;
    archive
        .capture("2005", "http://a.com/x.html", 200, "old")
        .await;
    archive
        .capture("2009", "http://a.com/x.html", 200, "new")
        .await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &["-s", SITE]).await;
    assert_eq!(read(root.path(), "2005/x.html"), "old");
    assert_eq!(read(root.path(), "2009/x.html"), "new");
}

#[tokio::test]
async fn existing_file_is_not_downloaded_again() {
    let archive = site_with(&[("2005", "http://a.com/x.html")]).await;
    archive
        .capture("2005", "http://a.com/x.html", 200, "remote")
        .await;
    let root = TempDir::new().expect("temp dir");
    fs::write(root.path().join("x.html"), "local").expect("write");
    run(&archive, root.path(), &[SITE]).await;
    assert_eq!(read(root.path(), "x.html"), "local");
    assert_eq!(archive.hits("2005", "http://a.com/x.html").await, 0);
}

#[tokio::test]
async fn error_response_is_skipped_by_default() {
    let archive = site_with(&[("2005", "http://a.com/gone.html")]).await;
    archive
        .capture("2005", "http://a.com/gone.html", 404, "not here")
        .await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &["--retries", "0", SITE]).await;
    assert!(!root.path().join("gone.html").exists());
    assert!(!root.path().join("gone.html.part").exists());
}

#[tokio::test]
async fn error_response_is_saved_with_all() {
    let archive = site_with(&[("2005", "http://a.com/gone.html")]).await;
    archive
        .capture("2005", "http://a.com/gone.html", 404, "not here")
        .await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &["-a", "--retries", "0", SITE]).await;
    assert_eq!(read(root.path(), "gone.html"), "not here");
}

#[tokio::test]
async fn empty_body_is_not_kept() {
    let archive = site_with(&[("2005", "http://a.com/empty.txt")]).await;
    archive
        .capture("2005", "http://a.com/empty.txt", 200, "")
        .await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &[SITE]).await;
    assert!(!root.path().join("empty.txt").exists());
}

#[tokio::test]
async fn file_blocking_a_directory_becomes_its_index() {
    // Newest first: `v1.0` is saved as a file, then needed as a directory.
    let archive = site_with(&[
        ("2009", "http://a.com/v1.0"),
        ("2005", "http://a.com/v1.0/notes.txt"),
    ])
    .await;
    archive
        .capture("2009", "http://a.com/v1.0", 200, "release page")
        .await;
    archive
        .capture("2005", "http://a.com/v1.0/notes.txt", 200, "notes")
        .await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &[SITE]).await;
    assert_eq!(read(root.path(), "v1.0/index.html"), "release page");
    assert_eq!(read(root.path(), "v1.0/notes.txt"), "notes");
}

#[tokio::test]
async fn transient_server_error_is_retried() {
    let archive = site_with(&[("2005", "http://a.com/flaky.html")]).await;
    wiremock::Mock::given(wiremock::matchers::path(common::capture_path(
        "2005",
        "http://a.com/flaky.html",
    )))
    .respond_with(wiremock::ResponseTemplate::new(503))
    .up_to_n_times(1)
    .with_priority(1)
    .mount(&archive.server)
    .await;
    archive
        .capture("2005", "http://a.com/flaky.html", 200, "recovered")
        .await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &["--retries", "1", SITE]).await;
    assert_eq!(read(root.path(), "flaky.html"), "recovered");
}

#[tokio::test]
async fn concurrent_downloads_fetch_every_file() {
    let originals: Vec<String> = (0..20)
        .map(|index| format!("http://a.com/f{index}.txt"))
        .collect();
    let rows: Vec<(&str, &str)> = originals
        .iter()
        .map(|original| ("2005", original.as_str()))
        .collect();
    let archive = site_with(&rows).await;
    for original in &originals {
        archive.capture("2005", original, 200, original).await;
    }
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &["-c", "8", SITE]).await;
    for (index, original) in originals.iter().enumerate() {
        assert_eq!(&read(root.path(), &format!("f{index}.txt")), original);
    }
}

#[tokio::test]
async fn non_ascii_url_is_saved_decoded() {
    let archive = site_with(&[("2005", "http://a.com/wiki/%C3%84.html")]).await;
    archive
        .capture("2005", "http://a.com/wiki/%C3%84.html", 200, "umlaut")
        .await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &[SITE]).await;
    assert_eq!(read(root.path(), "wiki/Ä.html"), "umlaut");
}

#[tokio::test]
async fn path_traversal_is_refused() {
    let archive = site_with(&[("2005", "http://a.com/../escape.txt")]).await;
    archive
        .capture("2005", "http://a.com/../escape.txt", 200, "pwned")
        .await;
    let parent = TempDir::new().expect("temp dir");
    let root = parent.path().join("site");
    run(&archive, &root, &[SITE]).await;
    assert!(!parent.path().join("escape.txt").exists());
}

#[tokio::test]
async fn exact_url_skips_wildcard_pages() {
    let archive = FakeArchive::start().await;
    archive
        .index(SITE, None, &[("2005", "http://a.com/")])
        .await;
    archive
        .index(WILDCARD, Some(0), &[("2005", "http://a.com/other.html")])
        .await;
    archive.capture("2005", "http://a.com/", 200, "home").await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &["-e", SITE]).await;
    assert_eq!(read(root.path(), "index.html"), "home");
    assert!(!root.path().join("other.html").exists());
}

#[tokio::test]
async fn filters_limit_downloaded_files() {
    let archive = site_with(&[
        ("2005", "http://a.com/a.gif"),
        ("2005", "http://a.com/b.html"),
        ("2005", "http://a.com/c.JPG"),
    ])
    .await;
    for name in ["a.gif", "b.html", "c.JPG"] {
        archive
            .capture("2005", &format!("http://a.com/{name}"), 200, name)
            .await;
    }
    let root = TempDir::new().expect("temp dir");
    run(
        &archive,
        root.path(),
        &["-o", r"/\.(gif|jpg)$/i", "-x", "a.gif", SITE],
    )
    .await;
    assert!(root.path().join("c.JPG").exists());
    assert!(!root.path().join("a.gif").exists());
    assert!(!root.path().join("b.html").exists());
}

#[tokio::test]
async fn failing_wildcard_page_keeps_earlier_pages() {
    let archive = site_with(&[("2005", "http://a.com/first.html")]).await;
    wiremock::Mock::given(wiremock::matchers::path("/cdx/search/cdx"))
        .and(wiremock::matchers::query_param("page", "1"))
        .respond_with(wiremock::ResponseTemplate::new(400))
        .mount(&archive.server)
        .await;
    archive
        .capture("2005", "http://a.com/first.html", 200, "kept")
        .await;
    let root = TempDir::new().expect("temp dir");
    run(&archive, root.path(), &["--retries", "0", SITE]).await;
    assert_eq!(read(root.path(), "first.html"), "kept");
}
