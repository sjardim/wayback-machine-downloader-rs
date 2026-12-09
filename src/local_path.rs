//! Maps an archived file to its location inside the backup directory.

use std::path::{Component, Path, PathBuf};

use crate::{Error, Result};

/// File name used when a URL points at a directory.
pub const INDEX_FILE: &str = "index.html";
/// Characters Windows forbids in file names; escaped as `%xx`.
const WINDOWS_RESERVED: &[char] = &[':', '*', '?', '&', '=', '<', '>', '\\', '|', '"'];

/// Characters Windows strips from the end of a file name.
const TRAILING_STRIPPED: [char; 2] = ['.', ' '];
/// File name stems that Windows maps to devices instead of files.
const WINDOWS_DEVICE_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];
/// Appended to a device name stem to make it an ordinary file name.
const DEVICE_NAME_MARK: char = '_';

/// Where an archived file is written locally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTarget {
    /// Directory that must exist before writing.
    pub dir: PathBuf,
    /// Full path of the file to write.
    pub file: PathBuf,
}

/// Computes the local target for `file_id` (the decoded URL path).
///
/// URLs ending in `/`, or whose last segment has no extension, are saved as
/// `index.html` inside a directory of that name. Set `escape_reserved` on
/// Windows to percent-escape characters the filesystem rejects.
///
/// # Errors
/// Returns [`Error::UnsafePath`] when a segment is `.`, `..`, or would not
/// stay a single file name on this OS (such as `\` on Windows).
pub fn local_target(
    root: &Path,
    file_id: &str,
    file_url: &str,
    escape_reserved: bool,
) -> Result<LocalTarget> {
    let segments = safe_segments(file_id, escape_reserved)?;
    let Some((last, parents)) = segments.split_last() else {
        return Ok(index_in(root.to_path_buf()));
    };
    if file_url.ends_with('/') || !last.contains('.') {
        return Ok(index_in(join(root, &segments)));
    }
    Ok(LocalTarget {
        dir: join(root, parents),
        file: join(root, &segments),
    })
}

fn index_in(dir: PathBuf) -> LocalTarget {
    let file = dir.join(INDEX_FILE);
    LocalTarget { dir, file }
}

fn join(root: &Path, segments: &[String]) -> PathBuf {
    segments
        .iter()
        .fold(root.to_path_buf(), |path, segment| path.join(segment))
}

/// Splits `file_id` into non empty segments, rejecting `.`, `..` and any
/// segment the host OS would read as more than one plain file name.
fn safe_segments(file_id: &str, escape_reserved: bool) -> Result<Vec<String>> {
    file_id
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| match segment {
            "." | ".." => Err(Error::UnsafePath(file_id.to_owned())),
            _ if escape_reserved => single_component(file_id, windows_safe(segment)),
            _ => single_component(file_id, segment.to_owned()),
        })
        .collect()
}

/// Keeps `segment` only if it is one ordinary path component on this OS.
///
/// On Windows `\` separates directories and `C:` names a drive, so such a
/// segment could escape the backup root when it is not escaped.
fn single_component(file_id: &str, segment: String) -> Result<String> {
    let mut components = Path::new(&segment).components();
    let is_plain = matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(name)), None) if name == segment.as_str()
    );
    if is_plain {
        Ok(segment)
    } else {
        Err(Error::UnsafePath(file_id.to_owned()))
    }
}

/// Makes `segment` a valid Windows file name that cannot alias another one.
fn windows_safe(segment: &str) -> String {
    avoid_device_name(escape_trailing_dots_and_spaces(&escape_reserved_chars(
        segment,
    )))
}

/// Replaces each reserved character with `%` and its lowercase hex code.
fn escape_reserved_chars(segment: &str) -> String {
    segment
        .chars()
        .map(|ch| {
            if WINDOWS_RESERVED.contains(&ch) {
                percent_escape(ch)
            } else {
                ch.to_string()
            }
        })
        .collect()
}

/// Windows silently drops trailing dots and spaces, so `a.` would alias `a`.
fn escape_trailing_dots_and_spaces(segment: &str) -> String {
    let kept = segment.trim_end_matches(TRAILING_STRIPPED);
    let tail: String = segment[kept.len()..].chars().map(percent_escape).collect();
    format!("{kept}{tail}")
}

/// `NUL.txt` would open a device; it becomes `NUL_.txt`.
fn avoid_device_name(segment: String) -> String {
    let stem_end = segment.find('.').unwrap_or(segment.len());
    let stem = &segment[..stem_end];
    if WINDOWS_DEVICE_NAMES
        .iter()
        .any(|name| stem.eq_ignore_ascii_case(name))
    {
        format!("{stem}{DEVICE_NAME_MARK}{}", &segment[stem_end..])
    } else {
        segment
    }
}

fn percent_escape(ch: char) -> String {
    format!("%{:x}", u32::from(ch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(file_id: &str, file_url: &str) -> LocalTarget {
        local_target(Path::new("out"), file_id, file_url, false).expect("safe path")
    }

    #[test]
    fn empty_id_is_root_index() {
        let result = target("", "http://a.com");
        assert_eq!(result.dir, PathBuf::from("out"));
        assert_eq!(result.file, PathBuf::from("out/index.html"));
    }

    #[test]
    fn file_with_extension_keeps_its_name() {
        let result = target("css/site.css", "http://a.com/css/site.css");
        assert_eq!(result.dir, PathBuf::from("out/css"));
        assert_eq!(result.file, PathBuf::from("out/css/site.css"));
    }

    #[test]
    fn segment_without_extension_becomes_index() {
        let result = target("about", "http://a.com/about");
        assert_eq!(result.dir, PathBuf::from("out/about"));
        assert_eq!(result.file, PathBuf::from("out/about/index.html"));
    }

    #[test]
    fn trailing_slash_url_becomes_index() {
        let result = target("v1.2", "http://a.com/v1.2/");
        assert_eq!(result.file, PathBuf::from("out/v1.2/index.html"));
    }

    #[test]
    fn empty_segments_are_ignored() {
        let result = target("a//b.txt", "http://a.com/a//b.txt");
        assert_eq!(result.file, PathBuf::from("out/a/b.txt"));
    }

    #[test]
    fn query_string_stays_in_file_name_on_unix() {
        let result = target("page.php?id=1", "http://a.com/page.php?id=1");
        assert_eq!(result.file, PathBuf::from("out/page.php?id=1"));
    }

    #[test]
    fn reserved_characters_are_escaped_when_requested() {
        let result = local_target(
            Path::new("out"),
            "p.php?a=1",
            "http://a.com/p.php?a=1",
            true,
        )
        .expect("safe path");
        assert_eq!(result.file, PathBuf::from("out/p.php%3fa%3d1"));
    }

    fn windows_file(file_id: &str) -> PathBuf {
        local_target(Path::new("out"), file_id, "http://a.com/x", true)
            .expect("safe path")
            .file
    }

    #[test]
    fn windows_device_names_get_a_suffix() {
        assert_eq!(windows_file("a/NUL.txt"), PathBuf::from("out/a/NUL_.txt"));
        assert_eq!(windows_file("com1"), PathBuf::from("out/com1_/index.html"));
        assert_eq!(
            windows_file("console.txt"),
            PathBuf::from("out/console.txt")
        );
    }

    #[test]
    fn windows_trailing_dots_and_spaces_are_escaped() {
        assert_eq!(
            windows_file("a/notes. .txt."),
            PathBuf::from("out/a/notes. .txt%2e")
        );
        assert_eq!(
            windows_file(".. /x.txt"),
            PathBuf::from("out/%2e%2e%20/x.txt")
        );
    }

    #[test]
    fn parent_directory_segment_is_rejected() {
        let error = local_target(Path::new("out"), "../etc/passwd", "x", false).unwrap_err();
        assert!(matches!(error, Error::UnsafePath(_)));
    }

    #[test]
    fn current_directory_segment_is_rejected() {
        assert!(local_target(Path::new("out"), "a/./b", "x", false).is_err());
    }

    #[test]
    fn escaped_backslash_stays_a_file_name() {
        assert_eq!(windows_file("a\\b.txt"), PathBuf::from("out/a%5cb.txt"));
    }

    #[cfg(windows)]
    #[test]
    fn unescaped_backslash_is_rejected_on_windows() {
        assert!(local_target(Path::new("out"), "\\", "x", false).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn unescaped_drive_prefix_is_rejected_on_windows() {
        assert!(local_target(Path::new("out"), "C:/x.txt", "x", false).is_err());
    }
}
