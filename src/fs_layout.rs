//! Creates directories, resolving clashes between files and directories.
//!
//! An archive may hold `/about.php` as a page and later `/about.php/team.html`.
//! The page was saved as a file named `about.php`; when a directory of that
//! name is needed, the file is moved to `about.php/index.html`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::fs;
use tracing::info;

use crate::local_path::INDEX_FILE;
use crate::{Error, Result};

/// Tag of the temporary name used while moving a file aside.
const MOVE_TAG: &str = "move";
/// Makes temporary names unique within this process.
static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

/// Ensures `dir` exists below `root`, turning blocking files into indexes.
///
/// # Errors
/// Returns [`Error::Io`] when a move or directory creation fails.
pub async fn ensure_dir(root: &Path, dir: &Path) -> Result<()> {
    for ancestor in lineage(root, dir) {
        if is_regular_file(&ancestor).await {
            promote_to_index(&ancestor).await?;
        }
    }
    fs::create_dir_all(dir)
        .await
        .map_err(|source| Error::io(dir, source))
}

/// A hidden, unique name next to `path`: `.<name>.<pid>-<n>.<tag>`.
///
/// Archived URLs practically never look like this, so it cannot collide
/// with a downloaded file or with another task's temporary file.
#[must_use]
pub fn unique_sibling(path: &Path, tag: &str) -> PathBuf {
    let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}-{id}.{tag}", std::process::id()));
    path.with_file_name(name)
}

/// Returns `true` if `path` is an existing directory.
pub async fn is_dir(path: &Path) -> bool {
    fs::metadata(path)
        .await
        .is_ok_and(|metadata| metadata.is_dir())
}

/// `root` and every directory between it and `dir`, outermost first.
fn lineage(root: &Path, dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = dir
        .ancestors()
        .take_while(|path| path.starts_with(root))
        .map(Path::to_path_buf)
        .collect();
    paths.reverse();
    paths
}

async fn is_regular_file(path: &Path) -> bool {
    // A missing path is the common case; real I/O errors resurface when the
    // directory is created right after.
    fs::metadata(path)
        .await
        .is_ok_and(|metadata| metadata.is_file())
}

/// Replaces the file at `path` with a directory holding it as `index.html`.
async fn promote_to_index(path: &Path) -> Result<()> {
    let temp = unique_sibling(path, MOVE_TAG);
    let index = path.join(INDEX_FILE);
    fs::rename(path, &temp)
        .await
        .map_err(|source| Error::io(path, source))?;
    fs::create_dir(path)
        .await
        .map_err(|source| Error::io(path, source))?;
    fs::rename(&temp, &index)
        .await
        .map_err(|source| Error::io(&index, source))?;
    info!("{} -> {}", path.display(), index.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[tokio::test]
    async fn creates_missing_directories() {
        let root = TempDir::new().expect("temp dir");
        let dir = root.path().join("a/b/c");
        ensure_dir(root.path(), &dir).await.expect("created");
        assert!(dir.is_dir());
    }

    #[tokio::test]
    async fn file_in_the_way_becomes_index() {
        let root = TempDir::new().expect("temp dir");
        let blocking = root.path().join("about");
        std::fs::write(&blocking, "page").expect("write");
        ensure_dir(root.path(), &blocking.join("team"))
            .await
            .expect("created");
        assert!(blocking.join("team").is_dir());
        assert_eq!(
            std::fs::read_to_string(blocking.join("index.html")).expect("read"),
            "page"
        );
    }

    #[tokio::test]
    async fn sibling_named_like_old_temp_suffix_is_untouched() {
        let root = TempDir::new().expect("temp dir");
        std::fs::write(root.path().join("about"), "page").expect("write");
        std::fs::write(root.path().join("about.temp"), "real capture").expect("write");
        ensure_dir(root.path(), &root.path().join("about/team"))
            .await
            .expect("created");
        assert_eq!(
            std::fs::read_to_string(root.path().join("about.temp")).expect("read"),
            "real capture"
        );
    }

    #[tokio::test]
    async fn existing_directory_is_kept() {
        let root = TempDir::new().expect("temp dir");
        let dir = root.path().join("kept");
        std::fs::create_dir(&dir).expect("mkdir");
        std::fs::write(dir.join("f.txt"), "x").expect("write");
        ensure_dir(root.path(), &dir).await.expect("created");
        assert!(dir.join("f.txt").is_file());
    }

    #[test]
    fn unique_siblings_differ_and_stay_in_the_same_directory() {
        let first = unique_sibling(Path::new("out/x.html"), "part");
        let second = unique_sibling(Path::new("out/x.html"), "part");
        assert_ne!(first, second);
        assert_eq!(first.parent(), Some(Path::new("out")));
        assert!(
            first
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(".x.html."))
        );
    }

    #[test]
    fn lineage_stops_at_root() {
        let paths = lineage(Path::new("out"), Path::new("out/a/b"));
        assert_eq!(
            paths,
            [
                PathBuf::from("out"),
                PathBuf::from("out/a"),
                PathBuf::from("out/a/b")
            ]
        );
    }
}
