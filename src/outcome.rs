//! Result of downloading one file, and how it is reported.

use std::path::PathBuf;

use reqwest::StatusCode;

use crate::file_list::FileEntry;

/// What happened to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Downloaded and written.
    Saved(PathBuf),
    /// Non success response written because of `--all`.
    SavedAnyway {
        /// Where the body was written.
        path: PathBuf,
        /// The HTTP status received.
        status: StatusCode,
    },
    /// Skipped because the local file already exists.
    AlreadyExists(PathBuf),
    /// Skipped because a newer capture in this run maps to the same file.
    Duplicate(PathBuf),
    /// The body was empty, so nothing was kept (as in the Ruby gem).
    Empty(PathBuf),
    /// Non success response, not written.
    Rejected(StatusCode),
    /// Any other failure, with its message.
    Failed(String),
}

impl Outcome {
    /// Returns `true` for outcomes the user must hear about even in `--quiet`.
    #[must_use]
    pub fn is_problem(&self) -> bool {
        matches!(self, Self::Rejected(_) | Self::Failed(_))
    }
}

/// Counts of outcomes for a whole run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    /// Files written, including `--all` error bodies.
    pub saved: usize,
    /// Files skipped: already present, duplicate, or empty.
    pub skipped: usize,
    /// Files that could not be saved.
    pub failed: usize,
}

impl Summary {
    /// Tallies `outcomes` into saved, skipped and failed counts.
    #[must_use]
    pub fn from_outcomes(outcomes: &[Outcome]) -> Self {
        outcomes
            .iter()
            .fold(Self::default(), |mut summary, outcome| {
                match outcome {
                    Outcome::Saved(_) | Outcome::SavedAnyway { .. } => summary.saved += 1,
                    Outcome::AlreadyExists(_) | Outcome::Duplicate(_) | Outcome::Empty(_) => {
                        summary.skipped += 1;
                    }
                    Outcome::Rejected(_) | Outcome::Failed(_) => summary.failed += 1,
                }
                summary
            })
    }
}

/// One output line per file, worded like the Ruby gem.
#[must_use]
pub fn describe(entry: &FileEntry, outcome: &Outcome, position: usize, total: usize) -> String {
    format!(
        "{} {} ({position}/{total})",
        entry.file_url,
        detail(outcome)
    )
}

fn detail(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Saved(path) => format!("-> {}", path.display()),
        Outcome::SavedAnyway { path, status } => {
            format!(
                "# HTTP {}, {} saved anyway.",
                status.as_u16(),
                path.display()
            )
        }
        Outcome::AlreadyExists(path) => format!("# {} already exists.", path.display()),
        Outcome::Duplicate(path) => {
            format!("# {} comes from a newer capture, skipped.", path.display())
        }
        Outcome::Empty(path) => format!("# {} was empty and was removed.", path.display()),
        Outcome::Rejected(status) => format!("# HTTP {}", status.as_u16()),
        Outcome::Failed(message) => format!("# {message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> FileEntry {
        FileEntry {
            file_url: "http://a.com:80/x.html".into(),
            timestamp: "20060111084756".into(),
            file_id: "x.html".into(),
        }
    }

    #[test]
    fn summary_counts_each_kind() {
        let outcomes = [
            Outcome::Saved("a".into()),
            Outcome::SavedAnyway {
                path: "b".into(),
                status: StatusCode::NOT_FOUND,
            },
            Outcome::AlreadyExists("c".into()),
            Outcome::Duplicate("d".into()),
            Outcome::Empty("e".into()),
            Outcome::Rejected(StatusCode::NOT_FOUND),
            Outcome::Failed("boom".into()),
        ];
        assert_eq!(
            Summary::from_outcomes(&outcomes),
            Summary {
                saved: 2,
                skipped: 3,
                failed: 2
            }
        );
    }

    #[test]
    fn describe_matches_ruby_wording() {
        let line = describe(&entry(), &Outcome::Saved("out/x.html".into()), 1, 3);
        assert_eq!(line, "http://a.com:80/x.html -> out/x.html (1/3)");
    }

    #[test]
    fn describe_reports_http_status() {
        let line = describe(&entry(), &Outcome::Rejected(StatusCode::NOT_FOUND), 2, 3);
        assert_eq!(line, "http://a.com:80/x.html # HTTP 404 (2/3)");
    }

    #[test]
    fn only_rejections_and_failures_are_problems() {
        assert!(Outcome::Failed("x".into()).is_problem());
        assert!(Outcome::Rejected(StatusCode::NOT_FOUND).is_problem());
        assert!(!Outcome::Empty("x".into()).is_problem());
    }
}
