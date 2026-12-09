//! User facing progress output for downloads.

use indicatif::{ProgressBar, ProgressStyle};

/// Layout of the progress bar.
const BAR_TEMPLATE: &str = "{elapsed_precise} [{bar:40}] {pos}/{len} files";

/// How much the user wants to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verbosity {
    /// Only the final summary.
    Quiet,
    /// One line per file, like the Ruby gem.
    Normal,
}

impl Verbosity {
    /// `Quiet` when `--quiet` was given.
    #[must_use]
    pub fn from_quiet_flag(is_quiet: bool) -> Self {
        if is_quiet { Self::Quiet } else { Self::Normal }
    }
}

/// Prints per file lines and drives an optional progress bar.
#[derive(Debug)]
pub struct Reporter {
    bar: Option<ProgressBar>,
    verbosity: Verbosity,
}

impl Reporter {
    /// Creates a reporter for `total` files; the bar is drawn only if asked.
    #[must_use]
    pub fn new(total: usize, show_bar: bool, verbosity: Verbosity) -> Self {
        let bar = show_bar.then(|| {
            let style = ProgressStyle::with_template(BAR_TEMPLATE)
                .unwrap_or_else(|_| ProgressStyle::default_bar());
            ProgressBar::new(total as u64).with_style(style)
        });
        Self { bar, verbosity }
    }

    /// Prints a line above the bar (or plainly when there is none).
    pub fn line(&self, message: &str) {
        if self.verbosity == Verbosity::Quiet {
            return;
        }
        match &self.bar {
            Some(bar) => bar.println(message),
            None => println!("{message}"),
        }
    }

    /// Prints a failure to stderr, whatever the verbosity.
    pub fn problem(&self, message: &str) {
        match &self.bar {
            Some(bar) => bar.suspend(|| eprintln!("{message}")),
            None => eprintln!("{message}"),
        }
    }

    /// Prints a status message unless quiet (no bar is drawn yet).
    pub fn status(verbosity: Verbosity, message: &str) {
        if verbosity != Verbosity::Quiet {
            println!("{message}");
        }
    }

    /// Marks one more file as processed.
    pub fn advance(&self) {
        if let Some(bar) = &self.bar {
            bar.inc(1);
        }
    }

    /// Removes the bar from the terminal.
    pub fn finish(&self) {
        if let Some(bar) = &self.bar {
            bar.finish_and_clear();
        }
    }
}
