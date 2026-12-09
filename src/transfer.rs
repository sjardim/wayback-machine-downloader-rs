//! Streaming responses to disk, and small filesystem helpers.

use std::io;
use std::path::{Path, PathBuf};

use reqwest::Response;
use tokio::fs;
use tokio::io::AsyncWriteExt;
use tracing::debug;
use url::Url;

use crate::{Error, Result};

/// Like `try_exists`, but a file sitting where a parent directory should be
/// counts as "not there": [`crate::fs_layout::ensure_dir`] moves it aside.
///
/// # Errors
/// Returns [`Error::Io`] for any other failure.
pub async fn file_exists(path: &Path) -> Result<bool> {
    match fs::try_exists(path).await {
        Ok(found) => Ok(found),
        Err(error) if error.kind() == io::ErrorKind::NotADirectory => Ok(false),
        Err(error) => Err(Error::io(path, error)),
    }
}

/// Renames `from` to `to` and returns `to`.
///
/// # Errors
/// Returns [`Error::Io`] when the rename fails.
pub async fn rename(from: &Path, to: PathBuf) -> Result<PathBuf> {
    fs::rename(from, &to)
        .await
        .map_err(|source| Error::io(&to, source))?;
    Ok(to)
}

/// Deletes an unfinished download.
///
/// # Errors
/// Returns [`Error::Io`] when the file cannot be removed.
pub async fn remove_part(part: &Path) -> Result<()> {
    fs::remove_file(part)
        .await
        .map_err(|source| Error::io(part, source))
}

/// Streams the body into `part`, removing it again if anything fails.
///
/// # Errors
/// Returns [`Error::Body`] when reading the response fails (worth a
/// retry) and [`Error::Io`] when writing fails.
pub async fn stream_to_file(response: Response, url: &Url, part: &Path) -> Result<u64> {
    let result = write_body(response, url, part).await;
    if result.is_err()
        && let Err(cleanup) = fs::remove_file(part).await
    {
        debug!("could not remove {}: {cleanup}", part.display());
    }
    result
}

async fn write_body(mut response: Response, url: &Url, part: &Path) -> Result<u64> {
    let io_error = |source| Error::io(part, source);
    let mut file = fs::File::create(part).await.map_err(io_error)?;
    let mut size = 0_u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|source| Error::body(url, source))?
    {
        file.write_all(&chunk).await.map_err(io_error)?;
        size += chunk.len() as u64;
    }
    file.flush().await.map_err(io_error)?;
    Ok(size)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[tokio::test]
    async fn path_below_a_file_does_not_exist() {
        let root = TempDir::new().expect("temp dir");
        std::fs::write(root.path().join("page"), "x").expect("write");
        assert!(
            !file_exists(&root.path().join("page/child.html"))
                .await
                .expect("no error")
        );
    }

    #[tokio::test]
    async fn rename_returns_destination() {
        let root = TempDir::new().expect("temp dir");
        let from = root.path().join("a");
        std::fs::write(&from, "x").expect("write");
        let to = rename(&from, root.path().join("b")).await.expect("renamed");
        assert!(to.is_file() && !from.exists());
    }

    #[tokio::test]
    async fn removing_a_missing_part_is_an_error() {
        let root = TempDir::new().expect("temp dir");
        assert!(remove_part(&root.path().join("missing")).await.is_err());
    }
}
