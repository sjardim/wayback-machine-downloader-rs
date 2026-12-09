//! Turns raw CDX snapshots into the list of files to download.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use tracing::{debug, info, warn};

use crate::file_id::file_id_from_url;
use crate::filter::Filter;

/// One CDX row: when a URL was captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// 14 digit `YYYYMMDDhhmmss` capture time; compares correctly as text.
    pub timestamp: String,
    /// The original URL as captured.
    pub original: String,
}

/// A file selected for download, serialized as-is by `--list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileEntry {
    /// The original URL.
    pub file_url: String,
    /// Capture time of the selected snapshot.
    pub timestamp: String,
    /// Decoded path below the host, used to build the local path.
    pub file_id: String,
}

/// The `--only` and `--exclude` filters applied to every URL.
#[derive(Debug, Clone, Default)]
pub struct UrlFilters {
    /// Keep only URLs matching this filter.
    pub only: Option<Filter>,
    /// Drop URLs matching this filter.
    pub exclude: Option<Filter>,
}

impl UrlFilters {
    /// Returns `true` when `url` passes both filters, logging why it did not.
    #[must_use]
    pub fn accepts(&self, url: &str) -> bool {
        if self
            .exclude
            .as_ref()
            .is_some_and(|filter| filter.matches(url))
        {
            info!("File url matches exclude filter, ignoring: {url}");
            return false;
        }
        if self
            .only
            .as_ref()
            .is_some_and(|filter| !filter.matches(url))
        {
            info!("File url doesn't match only filter, ignoring: {url}");
            return false;
        }
        true
    }
}

/// Keeps the most recent snapshot of each file, newest first.
#[must_use]
pub fn latest_per_file(snapshots: &[Snapshot], filters: &UrlFilters) -> Vec<FileEntry> {
    let mut entries: Vec<FileEntry> = Vec::new();
    let mut index_by_id: HashMap<String, usize> = HashMap::new();
    for (snapshot, file_id) in accepted(snapshots, filters, plain_id) {
        let entry = FileEntry::new(snapshot, file_id);
        match index_by_id.get(&entry.file_id) {
            Some(&index) if entries[index].timestamp > entry.timestamp => {}
            Some(&index) => entries[index] = entry,
            None => {
                index_by_id.insert(entry.file_id.clone(), entries.len());
                entries.push(entry);
            }
        }
    }
    entries.sort_by(|left, right| right.timestamp.cmp(&left.timestamp));
    entries
}

/// Keeps every distinct snapshot; each file id is prefixed with its timestamp.
#[must_use]
pub fn all_timestamps(snapshots: &[Snapshot], filters: &UrlFilters) -> Vec<FileEntry> {
    let mut seen = HashSet::new();
    accepted(snapshots, filters, timestamped_id)
        .filter_map(|(snapshot, file_id)| {
            if seen.insert(file_id.clone()) {
                Some(FileEntry::new(snapshot, file_id))
            } else {
                debug!("Duplicate file and timestamp combo, ignoring: {file_id}");
                None
            }
        })
        .collect()
}

impl FileEntry {
    fn new(snapshot: &Snapshot, file_id: String) -> Self {
        Self {
            file_url: snapshot.original.clone(),
            timestamp: snapshot.timestamp.clone(),
            file_id,
        }
    }
}

fn plain_id(snapshot: &Snapshot) -> Option<String> {
    file_id_from_url(&snapshot.original)
}

fn timestamped_id(snapshot: &Snapshot) -> Option<String> {
    plain_id(snapshot).map(|id| format!("{}/{id}", snapshot.timestamp))
}

/// Yields snapshots with a valid id that pass the filters, in input order.
fn accepted<'a>(
    snapshots: &'a [Snapshot],
    filters: &'a UrlFilters,
    id_of: fn(&Snapshot) -> Option<String>,
) -> impl Iterator<Item = (&'a Snapshot, String)> + 'a {
    snapshots
        .iter()
        .filter(|snapshot| snapshot.original.contains('/'))
        .filter_map(move |snapshot| {
            let file_id = id_of(snapshot);
            if file_id.is_none() {
                warn!("Malformed file url, ignoring: {}", snapshot.original);
            }
            file_id.map(|file_id| (snapshot, file_id))
        })
        .filter(|(snapshot, _)| filters.accepts(&snapshot.original))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(timestamp: &str, original: &str) -> Snapshot {
        Snapshot {
            timestamp: timestamp.to_owned(),
            original: original.to_owned(),
        }
    }

    fn filters(only: Option<&str>, exclude: Option<&str>) -> UrlFilters {
        UrlFilters {
            only: only.map(|raw| Filter::parse(raw).expect("valid filter")),
            exclude: exclude.map(|raw| Filter::parse(raw).expect("valid filter")),
        }
    }

    #[test]
    fn latest_snapshot_wins() {
        let rows = [
            snap("2005", "http://a.com/x.html"),
            snap("2009", "http://a.com:80/x.html"),
        ];
        let files = latest_per_file(&rows, &UrlFilters::default());
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].timestamp, "2009");
        assert_eq!(files[0].file_url, "http://a.com:80/x.html");
    }

    #[test]
    fn older_snapshot_does_not_replace_newer() {
        let rows = [
            snap("2009", "http://a.com/x.html"),
            snap("2005", "http://a.com/x.html"),
        ];
        assert_eq!(
            latest_per_file(&rows, &UrlFilters::default())[0].timestamp,
            "2009"
        );
    }

    #[test]
    fn latest_list_is_sorted_newest_first() {
        let rows = [
            snap("2001", "http://a.com/a"),
            snap("2003", "http://a.com/b"),
            snap("2002", "http://a.com/c"),
        ];
        let ids: Vec<_> = latest_per_file(&rows, &UrlFilters::default())
            .into_iter()
            .map(|f| f.file_id)
            .collect();
        assert_eq!(ids, ["b", "c", "a"]);
    }

    #[test]
    fn only_filter_keeps_matching_urls() {
        let rows = [
            snap("1", "http://a.com/menu.html"),
            snap("1", "http://a.com/x.gif"),
        ];
        let files = latest_per_file(&rows, &filters(Some("menu.html"), None));
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].file_id, "menu.html");
    }

    #[test]
    fn exclude_filter_drops_matching_urls() {
        let rows = [
            snap("1", "http://a.com/menu.html"),
            snap("1", "http://a.com/x.GIF"),
        ];
        let files = latest_per_file(&rows, &filters(None, Some(r"/\.gif$/i")));
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].file_id, "menu.html");
    }

    #[test]
    fn exclude_wins_over_only() {
        let rows = [snap("1", "http://a.com/menu.html")];
        assert!(latest_per_file(&rows, &filters(Some("menu"), Some("menu"))).is_empty());
    }

    #[test]
    fn rows_without_slash_are_skipped() {
        let rows = [snap("1", "garbage"), snap("1", "http://a.com/ok.html")];
        assert_eq!(latest_per_file(&rows, &UrlFilters::default()).len(), 1);
    }

    #[test]
    fn all_timestamps_keeps_each_capture() {
        let rows = [
            snap("2005", "http://a.com/x.html"),
            snap("2009", "http://a.com/x.html"),
        ];
        let ids: Vec<_> = all_timestamps(&rows, &UrlFilters::default())
            .into_iter()
            .map(|f| f.file_id)
            .collect();
        assert_eq!(ids, ["2005/x.html", "2009/x.html"]);
    }

    #[test]
    fn all_timestamps_drops_exact_duplicates() {
        let rows = [
            snap("2005", "http://a.com/x.html"),
            snap("2005", "http://a.com:80/x.html"),
        ];
        assert_eq!(all_timestamps(&rows, &UrlFilters::default()).len(), 1);
    }

    #[test]
    fn entry_serializes_like_ruby_list_output() {
        let entry = FileEntry {
            file_url: "http://a.com/x".into(),
            timestamp: "2005".into(),
            file_id: "x".into(),
        };
        let json = serde_json::to_string(&entry).expect("serializable");
        assert_eq!(
            json,
            r#"{"file_url":"http://a.com/x","timestamp":"2005","file_id":"x"}"#
        );
    }
}
