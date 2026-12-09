//! Tests of the compiled binary.

mod common;

use assert_cmd::Command;
use common::FakeArchive;
use predicates::prelude::*;
use tempfile::TempDir;

fn binary() -> Command {
    Command::cargo_bin("wayback_machine_downloader").expect("binary is built")
}

#[test]
fn help_lists_ruby_flags() {
    binary().arg("--help").assert().success().stdout(
        predicate::str::contains("--all-timestamps")
            .and(predicate::str::contains("--maximum-snapshot")),
    );
}

#[test]
fn short_v_prints_version() {
    binary()
        .arg("-v")
        .assert()
        .success()
        .stdout(predicate::str::contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn missing_url_is_a_usage_error() {
    binary()
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("<URL>"));
}

#[test]
fn invalid_regex_filter_fails_cleanly() {
    binary()
        .args(["-o", "/(/", "http://a.com"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("invalid filter regex"));
}

#[tokio::test(flavor = "multi_thread")]
async fn list_prints_json_on_stdout() {
    let archive = FakeArchive::start().await;
    archive
        .index("http://a.com", None, &[("2005", "http://a.com/")])
        .await;
    archive
        .index(
            "http://a.com/*",
            Some(0),
            &[("2009", "http://a.com/x.html")],
        )
        .await;
    let root = TempDir::new().expect("temp dir");
    let args = archive.args(root.path(), &["--list", "http://a.com"]);
    let output =
        tokio::task::spawn_blocking(move || binary().args(&args[1..]).output().expect("runs"))
            .await
            .expect("joined");
    assert!(output.status.success());
    let files: serde_json::Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    assert_eq!(files[0]["file_id"], "x.html");
    assert_eq!(files[0]["timestamp"], "2009");
    assert_eq!(files[1]["file_id"], "");
    assert!(String::from_utf8_lossy(&output.stderr).contains("found 2 snapshots"));
}

#[tokio::test(flavor = "multi_thread")]
async fn unreachable_archive_exits_with_error() {
    let root = TempDir::new().expect("temp dir");
    let directory = root.path().display().to_string();
    let output = tokio::task::spawn_blocking(move || {
        binary()
            .args([
                "--archive-url",
                "http://127.0.0.1:9",
                "--retries",
                "0",
                "-d",
                &directory,
                "http://a.com",
            ])
            .output()
            .expect("runs")
    })
    .await
    .expect("joined");
    assert_eq!(output.status.code(), Some(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn quiet_still_reports_failures_on_stderr() {
    let archive = FakeArchive::start().await;
    archive.index("http://a.com", None, &[]).await;
    archive
        .index(
            "http://a.com/*",
            Some(0),
            &[("2005", "http://a.com/gone.html")],
        )
        .await;
    archive
        .capture("2005", "http://a.com/gone.html", 404, "")
        .await;
    let root = TempDir::new().expect("temp dir");
    let args = archive.args(root.path(), &["-q", "--retries", "0", "http://a.com"]);
    let output =
        tokio::task::spawn_blocking(move || binary().args(&args[1..]).output().expect("runs"))
            .await
            .expect("joined");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("http://a.com/gone.html"),
        "stderr was: {stderr}"
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("gone.html"));
}
