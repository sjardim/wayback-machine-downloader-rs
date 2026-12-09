//! Concurrent download of archived files to disk.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures::{StreamExt, stream};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use reqwest::StatusCode;
use tokio::sync::Mutex;
use url::Url;

use crate::file_list::FileEntry;
use crate::fs_layout::{ensure_dir, is_dir, unique_sibling};
use crate::http::HttpClient;
use crate::local_path::{INDEX_FILE, LocalTarget, local_target};
use crate::outcome::{Outcome, Summary, describe};
use crate::report::Reporter;
use crate::retry::RetryOn;
use crate::transfer::{file_exists, remove_part, rename, stream_to_file};
use crate::{Error, Result};

/// Tag of the temporary file a download streams into.
const PART_TAG: &str = "part";
/// Characters a URL parser would rewrite or strip, escaped so the archive
/// receives the captured URL as recorded.
const CAPTURE_URL_UNSAFE: &AsciiSet = &CONTROLS.add(b' ').add(b'#').add(b'\\');

/// Settings for a download run.
#[derive(Debug, Clone)]
pub struct DownloadOptions {
    /// Backup directory every file is written below.
    pub root: PathBuf,
    /// Keep bodies of non success responses (`--all`).
    pub include_errors: bool,
    /// Number of files downloaded at the same time.
    pub concurrency: usize,
}

/// What to do with one entry, decided before any download starts.
enum Plan {
    Fetch(LocalTarget),
    Done(Outcome),
}

/// Result of one request, before the file is moved into place.
enum Fetched {
    Stored { status: StatusCode, size: u64 },
    Rejected(StatusCode),
}

/// Downloads [`FileEntry`] items from the archive.
#[derive(Debug)]
pub struct Downloader {
    http: Arc<HttpClient>,
    archive: Url,
    options: DownloadOptions,
    /// Serializes directory changes and final renames, so a file and a
    /// directory of the same name never race each other.
    layout_lock: Mutex<()>,
}

impl Downloader {
    /// Creates a downloader for the archive at `archive`.
    #[must_use]
    pub fn new(http: Arc<HttpClient>, archive: Url, options: DownloadOptions) -> Self {
        Self {
            http,
            archive,
            options,
            layout_lock: Mutex::new(()),
        }
    }

    /// Downloads every file, reporting each outcome as it completes.
    ///
    /// When several entries map to the same local file, only the first
    /// (the newest, as lists are sorted newest first) is downloaded.
    pub async fn download_all(&self, files: &[FileEntry], reporter: &Reporter) -> Summary {
        let processed = AtomicUsize::new(0);
        let outcomes: Vec<Outcome> = stream::iter(self.plan(files))
            .map(|(entry, plan)| async {
                let outcome = self.execute(entry, plan).await;
                let position = processed.fetch_add(1, Ordering::Relaxed) + 1;
                report(reporter, entry, &outcome, position, files.len());
                outcome
            })
            .buffer_unordered(self.options.concurrency.max(1))
            .collect()
            .await;
        Summary::from_outcomes(&outcomes)
    }

    fn plan<'a>(&self, files: &'a [FileEntry]) -> Vec<(&'a FileEntry, Plan)> {
        let mut claimed = HashSet::new();
        files
            .iter()
            .map(|entry| (entry, self.plan_one(entry, &mut claimed)))
            .collect()
    }

    fn plan_one(&self, entry: &FileEntry, claimed: &mut HashSet<PathBuf>) -> Plan {
        match local_target(
            &self.options.root,
            &entry.file_id,
            &entry.file_url,
            cfg!(windows),
        ) {
            Err(error) => Plan::Done(Outcome::Failed(error.to_string())),
            Ok(target) if !claimed.insert(target.file.clone()) => {
                Plan::Done(Outcome::Duplicate(target.file))
            }
            Ok(target) => Plan::Fetch(target),
        }
    }

    async fn execute(&self, entry: &FileEntry, plan: Plan) -> Outcome {
        match plan {
            Plan::Done(outcome) => outcome,
            Plan::Fetch(target) => self
                .fetch(entry, target)
                .await
                .unwrap_or_else(|error| Outcome::Failed(error.to_string())),
        }
    }

    async fn fetch(&self, entry: &FileEntry, target: LocalTarget) -> Result<Outcome> {
        if file_exists(&target.file).await? {
            return Ok(Outcome::AlreadyExists(target.file));
        }
        self.prepare_dir(&target.dir).await?;
        let url = snapshot_url(&self.archive, entry)?;
        let part = unique_sibling(&target.file, PART_TAG);
        match self
            .http
            .with_body_retries(&url, || self.fetch_once(&url, &part))
            .await?
        {
            Fetched::Rejected(status) => Ok(Outcome::Rejected(status)),
            Fetched::Stored { status, size } => {
                self.finalize(&part, target.file, status, size).await
            }
        }
    }

    async fn prepare_dir(&self, dir: &Path) -> Result<()> {
        let _guard = self.layout_lock.lock().await;
        ensure_dir(&self.options.root, dir).await
    }

    async fn fetch_once(&self, url: &Url, part: &Path) -> Result<Fetched> {
        let response = self.http.get_with(url, self.retry_policy()).await?;
        let status = response.status();
        if !status.is_success() && !self.options.include_errors {
            return Ok(Fetched::Rejected(status));
        }
        let size = stream_to_file(response, url, part).await?;
        Ok(Fetched::Stored { status, size })
    }

    fn retry_policy(&self) -> RetryOn {
        if self.options.include_errors {
            RetryOn::RateLimitOnly
        } else {
            RetryOn::TransientStatus
        }
    }

    /// Moves the finished part file in place, or drops it when empty.
    async fn finalize(
        &self,
        part: &Path,
        file: PathBuf,
        status: StatusCode,
        size: u64,
    ) -> Result<Outcome> {
        if size == 0 && !self.options.include_errors {
            remove_part(part).await?;
            return Ok(Outcome::Empty(file));
        }
        Ok(match self.place(part, file).await? {
            Ok(path) if status.is_success() => Outcome::Saved(path),
            Ok(path) => Outcome::SavedAnyway { path, status },
            Err(taken) => Outcome::Duplicate(taken),
        })
    }

    /// Renames `part` to `file` under the layout lock. If a directory took
    /// that name meanwhile, the file becomes its `index.html`, unless one is
    /// already there (then `Err` carries the occupied path).
    async fn place(
        &self,
        part: &Path,
        file: PathBuf,
    ) -> Result<std::result::Result<PathBuf, PathBuf>> {
        let _guard = self.layout_lock.lock().await;
        if !is_dir(&file).await {
            return rename(part, file).await.map(Ok);
        }
        let index = file.join(INDEX_FILE);
        if file_exists(&index).await? {
            remove_part(part).await?;
            return Ok(Err(index));
        }
        rename(part, index).await.map(Ok)
    }
}

/// The raw (`id_`) archive URL of a capture, without Wayback toolbar or rewriting.
///
/// # Errors
/// Returns [`Error::InvalidUrl`] when the captured URL cannot be embedded.
pub fn snapshot_url(archive: &Url, entry: &FileEntry) -> Result<Url> {
    let base = archive.as_str().trim_end_matches('/');
    let original = utf8_percent_encode(&entry.file_url, CAPTURE_URL_UNSAFE);
    Error::parse_url(&format!("{base}/web/{}id_/{original}", entry.timestamp))
}

fn report(
    reporter: &Reporter,
    entry: &FileEntry,
    outcome: &Outcome,
    position: usize,
    total: usize,
) {
    let line = describe(entry, outcome, position, total);
    if outcome.is_problem() {
        reporter.problem(&line);
    } else {
        reporter.line(&line);
    }
    reporter.advance();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpConfig;

    fn entry(file_url: &str, file_id: &str) -> FileEntry {
        FileEntry {
            file_url: file_url.into(),
            timestamp: "20060111084756".into(),
            file_id: file_id.into(),
        }
    }

    fn archive() -> Url {
        Url::parse("https://web.archive.org/").expect("valid")
    }

    #[test]
    fn snapshot_url_uses_raw_id_mode() {
        let url =
            snapshot_url(&archive(), &entry("http://a.com:80/x.html", "x.html")).expect("valid");
        assert_eq!(
            url.as_str(),
            "https://web.archive.org/web/20060111084756id_/http://a.com:80/x.html"
        );
    }

    #[test]
    fn snapshot_url_keeps_backslash_and_hash_from_the_capture() {
        let url =
            snapshot_url(&archive(), &entry("http://a.com/x\\y.html#top", "x")).expect("valid");
        assert_eq!(
            url.path(),
            "/web/20060111084756id_/http://a.com/x%5Cy.html%23top"
        );
        assert_eq!(url.fragment(), None);
    }

    #[test]
    fn entries_sharing_a_local_file_are_planned_once() {
        let http = Arc::new(HttpClient::new(HttpConfig::default()).expect("client"));
        let options = DownloadOptions {
            root: "out".into(),
            include_errors: false,
            concurrency: 1,
        };
        let downloader = Downloader::new(http, archive(), options);
        let files = [
            entry("http://a.com/", ""),
            entry("http://a.com/index.html", "index.html"),
        ];
        let plans = downloader.plan(&files);
        assert!(matches!(plans[0].1, Plan::Fetch(_)));
        assert!(
            matches!(&plans[1].1, Plan::Done(Outcome::Duplicate(path)) if path == Path::new("out/index.html"))
        );
    }
}
