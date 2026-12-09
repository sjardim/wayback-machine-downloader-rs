//! Validated run configuration built from [`Args`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use url::Url;

use crate::cdx::{CdxQuery, CdxScope};
use crate::cli::Args;
use crate::file_list::UrlFilters;
use crate::filter::Filter;
use crate::http::HttpConfig;
use crate::report::Verbosity;
use crate::{Error, Result};

/// Directory used when `--directory` is not given.
const DEFAULT_BACKUP_DIR: &str = "websites";

/// What the run produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Print the file list as JSON (`--list`).
    List,
    /// Download the files.
    Download,
}

impl Mode {
    fn from_list_flag(is_list: bool) -> Self {
        if is_list { Self::List } else { Self::Download }
    }
}

/// Everything a run needs, validated.
#[derive(Debug, Clone)]
pub struct Config {
    /// The website as given by the user.
    pub base_url: String,
    /// Directory files are written below.
    pub backup_path: PathBuf,
    /// List or download.
    pub mode: Mode,
    /// Keep every capture instead of only the latest (`--all-timestamps`).
    pub all_timestamps: bool,
    /// Exact URL or whole site, and page limit.
    pub scope: CdxScope,
    /// Status and time range of captures.
    pub query: CdxQuery,
    /// `--only` and `--exclude`.
    pub filters: UrlFilters,
    /// Parallel downloads.
    pub concurrency: usize,
    /// Network settings.
    pub http: HttpConfig,
    /// Archive host.
    pub archive_url: Url,
    /// Output level.
    pub verbosity: Verbosity,
}

impl Config {
    /// Validates `args`.
    ///
    /// # Errors
    /// Returns an error for an invalid filter regex or archive URL.
    pub fn from_args(args: Args) -> Result<Self> {
        Ok(Self {
            backup_path: backup_path(args.directory.as_deref(), &args.url),
            mode: Mode::from_list_flag(args.list),
            all_timestamps: args.all_timestamps,
            scope: CdxScope {
                exact_url: args.exact_url,
                max_pages: args.maximum_pages,
            },
            query: cdx_query(&args),
            filters: url_filters(&args)?,
            // The Ruby gem treated `-c 0` as one download at a time.
            concurrency: args.concurrency.max(1),
            http: http_config(&args),
            archive_url: Error::parse_url(&args.archive_url)?,
            verbosity: Verbosity::from_quiet_flag(args.quiet),
            base_url: args.url,
        })
    }
}

/// The host part of `base_url`, used to name the default backup directory.
#[must_use]
pub fn backup_name(base_url: &str) -> &str {
    if base_url.contains("//") {
        base_url.split('/').nth(2).unwrap_or(base_url)
    } else {
        base_url
    }
}

/// `directory` if given, otherwise `websites/<host>`.
#[must_use]
pub fn backup_path(directory: Option<&Path>, base_url: &str) -> PathBuf {
    directory.map_or_else(
        || Path::new(DEFAULT_BACKUP_DIR).join(backup_name(base_url)),
        Path::to_path_buf,
    )
}

fn cdx_query(args: &Args) -> CdxQuery {
    // The Ruby gem ignored a zero timestamp.
    let non_zero = |value: Option<u64>| value.filter(|&timestamp| timestamp != 0);
    CdxQuery {
        include_errors: args.all,
        from: non_zero(args.from),
        to: non_zero(args.to),
    }
}

fn url_filters(args: &Args) -> Result<UrlFilters> {
    Ok(UrlFilters {
        only: args.only.as_deref().map(Filter::parse).transpose()?,
        exclude: args.exclude.as_deref().map(Filter::parse).transpose()?,
    })
}

fn http_config(args: &Args) -> HttpConfig {
    HttpConfig {
        timeout: Duration::from_secs(args.timeout),
        retries: args.retries,
        requests_per_second: args.rate_limit,
        ..HttpConfig::default()
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    fn config(args: &[&str]) -> Result<Config> {
        Config::from_args(Args::parse_from(
            std::iter::once("wmd").chain(args.iter().copied()),
        ))
    }

    #[test]
    fn backup_name_is_host_of_url() {
        assert_eq!(
            backup_name("http://www.onlyfreegames.net"),
            "www.onlyfreegames.net"
        );
    }

    #[test]
    fn backup_name_of_bare_domain_is_itself() {
        assert_eq!(
            backup_name("www.onlyfreegames.net"),
            "www.onlyfreegames.net"
        );
    }

    #[test]
    fn default_backup_path_is_under_websites() {
        assert_eq!(
            backup_path(None, "http://a.com/x"),
            PathBuf::from("websites/a.com")
        );
    }

    #[test]
    fn directory_overrides_backup_path() {
        assert_eq!(
            backup_path(Some(Path::new("out/")), "http://a.com"),
            PathBuf::from("out/")
        );
    }

    #[test]
    fn zero_timestamps_are_ignored() {
        let config = config(&["-f", "0", "-t", "2010", "http://a.com"]).expect("valid");
        assert_eq!((config.query.from, config.query.to), (None, Some(2010)));
    }

    #[test]
    fn zero_concurrency_means_one() {
        assert_eq!(
            config(&["-c", "0", "http://a.com"])
                .expect("valid")
                .concurrency,
            1
        );
    }

    #[test]
    fn invalid_filter_regex_is_rejected() {
        assert!(matches!(
            config(&["-o", "/(/", "http://a.com"]),
            Err(Error::InvalidFilter { .. })
        ));
    }

    #[test]
    fn list_flag_selects_list_mode() {
        assert_eq!(
            config(&["-l", "http://a.com"]).expect("valid").mode,
            Mode::List
        );
    }
}
