//! Derives a file id (decoded path below the host) from a captured URL.

use percent_encoding::percent_decode_str;

use crate::tidy_bytes::tidy_bytes;

/// `scheme:`, empty, and host: the parts before the path in `url.split('/')`.
const HOST_PARTS: usize = 3;

/// Extracts the decoded path below the host from a captured URL.
///
/// Returns `None` for URLs that have no host part or whose bytes cannot be
/// repaired into UTF-8.
#[must_use]
pub fn file_id_from_url(url: &str) -> Option<String> {
    let mut parts: Vec<&str> = url.split('/').collect();
    // Ruby's String#split drops trailing empty fields; keep that behavior.
    while parts.last() == Some(&"") {
        parts.pop();
    }
    let path = parts.get(HOST_PARTS..)?.join("/");
    cgi_unescape(&path)
}

/// Decodes like Ruby's `CGI.unescape`: `+` is a space, then `%xx` escapes.
fn cgi_unescape(raw: &str) -> Option<String> {
    let spaced = raw.replace('+', " ");
    let bytes: Vec<u8> = percent_decode_str(&spaced).collect();
    tidy_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_id_is_path_after_host() {
        assert_eq!(
            file_id_from_url("http://a.com:80/x/y.html").as_deref(),
            Some("x/y.html")
        );
    }

    #[test]
    fn file_id_of_root_is_empty() {
        assert_eq!(file_id_from_url("http://a.com/").as_deref(), Some(""));
        assert_eq!(file_id_from_url("http://a.com").as_deref(), Some(""));
    }

    #[test]
    fn file_id_drops_trailing_slashes() {
        assert_eq!(
            file_id_from_url("http://a.com/dir/").as_deref(),
            Some("dir")
        );
    }

    #[test]
    fn file_id_is_percent_and_plus_decoded() {
        assert_eq!(
            file_id_from_url("https://a.org/wiki/%C3%84+b").as_deref(),
            Some("wiki/Ä b")
        );
    }

    #[test]
    fn file_id_repairs_latin1_escapes() {
        assert_eq!(
            file_id_from_url("http://a.com/caf%E9").as_deref(),
            Some("café")
        );
    }

    #[test]
    fn file_id_without_host_is_none() {
        assert_eq!(file_id_from_url("a.com/x"), None);
    }
}
