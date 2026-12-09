//! Command line arguments, compatible with the Ruby gem's flags.

use std::path::PathBuf;

use clap::{ArgAction, Parser};

use crate::cdx::DEFAULT_ARCHIVE_URL;
use crate::http::{DEFAULT_RETRIES, DEFAULT_TIMEOUT_SECS};

/// Download an entire website from the Wayback Machine.
#[derive(Debug, Clone, Parser)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each bool is an independent CLI switch"
)]
#[command(
    name = "wayback_machine_downloader",
    version,
    disable_version_flag = true
)]
pub struct Args {
    /// Website to download (e.g. <http://example.com>)
    pub url: String,

    /// Directory to save the downloaded files into [default: ./websites/ plus the domain name]
    #[arg(short = 'd', long, value_name = "PATH")]
    pub directory: Option<PathBuf>,

    /// Download all snapshots/timestamps for a given website
    #[arg(short = 's', long)]
    pub all_timestamps: bool,

    /// Only files on or after timestamp supplied (ie. 20060716231334)
    #[arg(short = 'f', long = "from", value_name = "TIMESTAMP")]
    pub from: Option<u64>,

    /// Only files on or before timestamp supplied (ie. 20100916231334)
    #[arg(short = 't', long = "to", value_name = "TIMESTAMP")]
    pub to: Option<u64>,

    /// Download only the url provided and not the full site
    #[arg(short = 'e', long)]
    pub exact_url: bool,

    /// Restrict downloading to urls that match this filter (use // notation for a regex)
    #[arg(short = 'o', long = "only", value_name = "ONLY_FILTER")]
    pub only: Option<String>,

    /// Skip downloading of urls that match this filter (use // notation for a regex)
    #[arg(short = 'x', long = "exclude", value_name = "EXCLUDE_FILTER")]
    pub exclude: Option<String>,

    /// Expand downloading to error files (40x and 50x) and redirections (30x)
    #[arg(short = 'a', long)]
    pub all: bool,

    /// Number of multiple files to download at a time
    #[arg(short = 'c', long, value_name = "NUMBER", default_value_t = 1)]
    pub concurrency: usize,

    /// Maximum snapshot pages to consider (about 150,000 snapshots per page)
    #[arg(
        short = 'p',
        long = "maximum-snapshot",
        value_name = "NUMBER",
        default_value_t = 100
    )]
    pub maximum_pages: u32,

    /// Only list file urls in a JSON format with the archived timestamps, won't download anything
    #[arg(short = 'l', long)]
    pub list: bool,

    /// Retries for failed requests (network errors, 429 and 5xx)
    #[arg(long, value_name = "NUMBER", default_value_t = DEFAULT_RETRIES)]
    pub retries: u32,

    /// Seconds allowed to connect, and between received data
    #[arg(long, value_name = "SECONDS", default_value_t = DEFAULT_TIMEOUT_SECS)]
    pub timeout: u64,

    /// Maximum requests per second sent to the archive
    #[arg(long, value_name = "REQUESTS_PER_SECOND", value_parser = parse_rate)]
    pub rate_limit: Option<f64>,

    /// Print only the final summary
    #[arg(short = 'q', long, conflicts_with = "verbose")]
    pub quiet: bool,

    /// Print diagnostic messages (ignored files, retries)
    #[arg(long)]
    pub verbose: bool,

    /// Archive host to talk to (for mirrors and tests)
    #[arg(long, value_name = "URL", default_value = DEFAULT_ARCHIVE_URL, hide = true)]
    pub archive_url: String,

    /// Display version
    #[arg(short = 'v', short_alias = 'V', long, action = ArgAction::Version)]
    pub version: Option<bool>,
}

fn parse_rate(raw: &str) -> Result<f64, String> {
    let rate: f64 = raw
        .parse()
        .map_err(|_| format!("`{raw}` is not a number"))?;
    if rate.is_finite() && rate > 0.0 {
        Ok(rate)
    } else {
        Err("rate must be greater than zero".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    fn parse(args: &[&str]) -> Args {
        Args::try_parse_from(std::iter::once("wmd").chain(args.iter().copied()))
            .expect("valid args")
    }

    #[test]
    fn command_definition_is_valid() {
        Args::command().debug_assert();
    }

    #[test]
    fn ruby_short_flags_are_accepted() {
        let args = parse(&[
            "-d",
            "out",
            "-s",
            "-f",
            "2005",
            "-t",
            "2010",
            "-e",
            "-o",
            "a",
            "-x",
            "b",
            "-a",
            "-c",
            "4",
            "-p",
            "2",
            "-l",
            "http://a.com",
        ]);
        assert_eq!(args.directory, Some(PathBuf::from("out")));
        assert!(args.all_timestamps && args.exact_url && args.all && args.list);
        assert_eq!((args.from, args.to), (Some(2005), Some(2010)));
        assert_eq!((args.concurrency, args.maximum_pages), (4, 2));
        assert_eq!(
            (args.only.as_deref(), args.exclude.as_deref()),
            (Some("a"), Some("b"))
        );
    }

    #[test]
    fn defaults_match_ruby() {
        let args = parse(&["http://a.com"]);
        assert_eq!(
            (args.concurrency, args.maximum_pages, args.retries),
            (1, 100, 3)
        );
        assert_eq!(args.archive_url, DEFAULT_ARCHIVE_URL);
    }

    #[test]
    fn rate_limit_must_be_positive() {
        assert!(Args::try_parse_from(["wmd", "--rate-limit", "0", "http://a.com"]).is_err());
        assert_eq!(
            parse(&["--rate-limit", "2.5", "http://a.com"]).rate_limit,
            Some(2.5)
        );
    }

    #[test]
    fn quiet_conflicts_with_verbose() {
        assert!(Args::try_parse_from(["wmd", "-q", "--verbose", "http://a.com"]).is_err());
    }
}
