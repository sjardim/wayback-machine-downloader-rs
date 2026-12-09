//! Orchestrates a run: query the CDX index, then list or download.

use std::io::{self, IsTerminal};
use std::sync::Arc;
use std::time::Instant;

use crate::cdx::CdxClient;
use crate::config::{Config, Mode};
use crate::downloader::{DownloadOptions, Downloader};
use crate::file_list::{FileEntry, Snapshot, all_timestamps, latest_per_file};
use crate::http::HttpClient;
use crate::list::write_list;
use crate::outcome::Summary;
use crate::report::{Reporter, Verbosity};
use crate::{Error, Result};

/// Runs the whole tool for `config`.
///
/// # Errors
/// Returns an error when the CDX index cannot be read or output fails.
/// Individual download failures are reported, not returned.
pub async fn run(config: Config) -> Result<()> {
    let http = Arc::new(HttpClient::new(config.http.clone())?);
    let files = collect_files(&http, &config).await?;
    match config.mode {
        Mode::List => print_list(&files),
        Mode::Download => {
            download(http, &config, &files).await;
            Ok(())
        }
    }
}

/// Queries the index and applies curation and filters.
///
/// # Errors
/// Propagates CDX request failures.
pub async fn collect_files(http: &Arc<HttpClient>, config: &Config) -> Result<Vec<FileEntry>> {
    let cdx = CdxClient::new(Arc::clone(http), &config.archive_url)?;
    let is_chatty = config.verbosity != Verbosity::Quiet;
    progress(is_chatty, "Getting snapshot pages");
    let mut on_page = || progress(is_chatty, ".");
    let snapshots = cdx
        .fetch_all(&config.base_url, config.scope, &config.query, &mut on_page)
        .await?;
    progress(
        is_chatty,
        &format!(" found {} snapshots to consider.\n", snapshots.len()),
    );
    Ok(curate(&snapshots, config))
}

/// Index progress goes to stderr so `--list` output stays valid JSON.
fn progress(is_chatty: bool, text: &str) {
    if is_chatty {
        eprint!("{text}");
    }
}

fn curate(snapshots: &[Snapshot], config: &Config) -> Vec<FileEntry> {
    if config.all_timestamps {
        all_timestamps(snapshots, &config.filters)
    } else {
        latest_per_file(snapshots, &config.filters)
    }
}

fn print_list(files: &[FileEntry]) -> Result<()> {
    write_list(&mut io::stdout().lock(), files).map_err(|source| Error::io("<stdout>", source))
}

async fn download(http: Arc<HttpClient>, config: &Config, files: &[FileEntry]) {
    if !announce(config, files.len()) {
        return;
    }
    let started = Instant::now();
    let summary = run_downloads(http, config, files).await;
    let backup = config.backup_path.display().to_string();
    print_summary(&summary, started.elapsed().as_secs_f64(), &backup);
}

/// Prints the run banner; returns `false` (after hints) when there is nothing to do.
fn announce(config: &Config, file_count: usize) -> bool {
    let backup = config.backup_path.display();
    let banner = format!(
        "Downloading {} to {backup} from Wayback Machine archives.\n",
        config.base_url
    );
    Reporter::status(config.verbosity, &banner);
    if file_count == 0 {
        print_empty_hints(config);
        return false;
    }
    Reporter::status(
        config.verbosity,
        &format!("{file_count} files to download:"),
    );
    true
}

fn print_summary(summary: &Summary, seconds: f64, backup: &str) {
    let Summary {
        saved,
        skipped,
        failed,
    } = summary;
    println!(
        "\nDownload completed in {seconds:.2}s, saved in {backup} ({saved} saved, {skipped} skipped, {failed} failed)"
    );
}

async fn run_downloads(http: Arc<HttpClient>, config: &Config, files: &[FileEntry]) -> Summary {
    let reporter = Reporter::new(files.len(), io::stdout().is_terminal(), config.verbosity);
    let options = DownloadOptions {
        root: config.backup_path.clone(),
        include_errors: config.query.include_errors,
        concurrency: config.concurrency,
    };
    let summary = Downloader::new(http, config.archive_url.clone(), options)
        .download_all(files, &reporter)
        .await;
    reporter.finish();
    summary
}

fn print_empty_hints(config: &Config) {
    println!("No files to download.\nPossible reasons:");
    println!("\t* Site is not in Wayback Machine Archive.");
    if config.query.from.is_some() {
        println!("\t* From timestamp too much in the future.");
    }
    if config.query.to.is_some() {
        println!("\t* To timestamp too much in the past.");
    }
    if config.filters.only.is_some() {
        println!("\t* Only filter too restrictive.");
    }
    if config.filters.exclude.is_some() {
        println!("\t* Exclude filter too wide.");
    }
}
