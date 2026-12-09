//! Command line entry point.

use std::process::ExitCode;

use clap::Parser;
use tracing_subscriber::EnvFilter;
use wayback_machine_downloader::cli::Args;
use wayback_machine_downloader::config::Config;
use wayback_machine_downloader::{Result, app};

/// Log level with `--quiet`.
const QUIET_LOG_LEVEL: &str = "error";
/// Log level with `--verbose`.
const VERBOSE_LOG_LEVEL: &str = "debug";
/// Log level otherwise: warnings such as incomplete index pages.
const DEFAULT_LOG_LEVEL: &str = "warn";

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    init_tracing(&args);
    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Args) -> Result<()> {
    app::run(Config::from_args(args)?).await
}

/// Logs go to stderr so `--list` output on stdout stays valid JSON.
/// `RUST_LOG` overrides the level chosen by `--quiet` / `--verbose`.
fn init_tracing(args: &Args) {
    let level = match (args.quiet, args.verbose) {
        (true, _) => QUIET_LOG_LEVEL,
        (_, true) => VERBOSE_LOG_LEVEL,
        _ => DEFAULT_LOG_LEVEL,
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .without_time()
        .init();
}
