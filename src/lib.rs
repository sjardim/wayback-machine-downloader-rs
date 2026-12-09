//! Download an entire website from the Wayback Machine.
//!
//! Rust port of the `wayback_machine_downloader` Ruby gem. Pure modules
//! (filters, byte repair, path mapping, file list curation) are kept apart
//! from I/O modules (HTTP, CDX client, downloader) so they can be tested
//! without a network.

pub mod app;
pub mod cdx;
pub mod cli;
pub mod config;
pub mod downloader;
pub mod error;
pub mod file_id;
pub mod file_list;
pub mod filter;
pub mod fs_layout;
pub mod http;
pub mod list;
pub mod local_path;
pub mod outcome;
pub mod rate_limit;
pub mod report;
pub mod retry;
pub mod tidy_bytes;
pub mod transfer;

pub use error::{Error, Result};
