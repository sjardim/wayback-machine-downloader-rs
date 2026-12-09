//! Concurrency, conflict and failure handling against a fake archive.

mod common;

use std::fs;
use std::path::Path;
use std::time::Duration;

use common::{FakeArchive, capture_path};
use tempfile::TempDir;
use wayback_machine_downloader::app;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, ResponseTemplate};

const SITE: &str = "http://a.com";
const WILDCARD: &str = "http://a.com/*";

async fn site_with(rows: &[(&str, &str)]) -> FakeArchive {
    let archive = FakeArchive::start().await;
    archive.index(SITE, None, &[]).await;
    archive.index(WILDCARD, Some(0), rows).await;
    archive
}

fn leftovers(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).expect("readable").flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_dir() {
                pending.push(entry.path());
            } else if name.starts_with('.') {
                found.push(name);
            }
        }
    }
    found
}

#[tokio::test]
async fn urls_mapping_to_the_same_file_do_not_corrupt_it() {
    let archive = site_with(&[
        ("2009", "http://a.com/"),
        ("2005", "http://a.com/index.html"),
    ])
    .await;
    let slow = ResponseTemplate::new(200)
        .set_body_string("newest")
        .set_delay(Duration::from_millis(200));
    Mock::given(path(capture_path("2009", "http://a.com/")))
        .respond_with(slow)
        .mount(&archive.server)
        .await;
    archive
        .capture("2005", "http://a.com/index.html", 200, "older")
        .await;
    let root = TempDir::new().expect("temp dir");
    app::run(archive.config(root.path(), &["-c", "4", SITE]))
        .await
        .expect("run succeeds");
    assert_eq!(
        fs::read_to_string(root.path().join("index.html")).expect("saved"),
        "newest"
    );
    assert_eq!(archive.hits("2005", "http://a.com/index.html").await, 0);
    assert!(leftovers(root.path()).is_empty());
}

#[tokio::test]
async fn file_finishing_after_its_directory_becomes_index() {
    let archive = site_with(&[
        ("2009", "http://a.com/x.php"),
        ("2005", "http://a.com/x.php/y.html"),
    ])
    .await;
    let slow = ResponseTemplate::new(200)
        .set_body_string("page")
        .set_delay(Duration::from_millis(200));
    Mock::given(path(capture_path("2009", "http://a.com/x.php")))
        .respond_with(slow)
        .mount(&archive.server)
        .await;
    archive
        .capture("2005", "http://a.com/x.php/y.html", 200, "child")
        .await;
    let root = TempDir::new().expect("temp dir");
    app::run(archive.config(root.path(), &["-c", "2", SITE]))
        .await
        .expect("run succeeds");
    assert_eq!(
        fs::read_to_string(root.path().join("x.php/index.html")).expect("saved"),
        "page"
    );
    assert_eq!(
        fs::read_to_string(root.path().join("x.php/y.html")).expect("saved"),
        "child"
    );
    assert!(leftovers(root.path()).is_empty());
}

#[tokio::test]
async fn archived_server_error_is_not_retried_with_all() {
    let archive = site_with(&[("2005", "http://a.com/broken.html")]).await;
    archive
        .capture(
            "2005",
            "http://a.com/broken.html",
            500,
            "archived error page",
        )
        .await;
    let root = TempDir::new().expect("temp dir");
    app::run(archive.config(root.path(), &["-a", "--retries", "3", SITE]))
        .await
        .expect("run succeeds");
    assert_eq!(archive.hits("2005", "http://a.com/broken.html").await, 1);
    assert_eq!(
        fs::read_to_string(root.path().join("broken.html")).expect("saved"),
        "archived error page"
    );
}

#[tokio::test]
async fn unparsable_first_index_page_is_an_error() {
    let archive = FakeArchive::start().await;
    Mock::given(path("/cdx/search/cdx"))
        .and(query_param("url", SITE))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>maintenance</html>"))
        .mount(&archive.server)
        .await;
    let root = TempDir::new().expect("temp dir");
    assert!(
        app::run(archive.config(root.path(), &[SITE]))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn one_failing_file_does_not_stop_the_others() {
    let archive = site_with(&[
        ("2005", "http://a.com/../escape.txt"),
        ("2005", "http://a.com/ok.txt"),
    ])
    .await;
    archive
        .capture("2005", "http://a.com/ok.txt", 200, "fine")
        .await;
    let root = TempDir::new().expect("temp dir");
    app::run(archive.config(root.path(), &[SITE]))
        .await
        .expect("run succeeds");
    assert_eq!(
        fs::read_to_string(root.path().join("ok.txt")).expect("saved"),
        "fine"
    );
}
