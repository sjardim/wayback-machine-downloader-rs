//! JSON output for `--list`.

use std::io::{self, Write};

use crate::file_list::FileEntry;

/// Writes `files` as a JSON array with one entry per line, like the Ruby gem.
///
/// # Errors
/// Returns any error from writing to `out`.
pub fn write_list(out: &mut impl Write, files: &[FileEntry]) -> io::Result<()> {
    writeln!(out, "[")?;
    for (index, file) in files.iter().enumerate() {
        let separator = if index + 1 < files.len() { "," } else { "" };
        let json = serde_json::to_string(file).map_err(io::Error::other)?;
        writeln!(out, "{json}{separator}")?;
    }
    writeln!(out, "]")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(files: &[FileEntry]) -> String {
        let mut out = Vec::new();
        write_list(&mut out, files).expect("in memory write");
        String::from_utf8(out).expect("utf-8")
    }

    fn entry(file_id: &str) -> FileEntry {
        FileEntry {
            file_url: format!("http://a.com/{file_id}"),
            timestamp: "2005".into(),
            file_id: file_id.into(),
        }
    }

    #[test]
    fn one_entry_per_line_with_commas() {
        let text = render(&[entry("a"), entry("b")]);
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[1].ends_with("},"));
        assert!(lines[2].ends_with('}'));
    }

    #[test]
    fn output_is_valid_json() {
        let parsed: serde_json::Value =
            serde_json::from_str(&render(&[entry("a"), entry("b")])).expect("json");
        assert_eq!(parsed.as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn empty_list_is_empty_array() {
        assert_eq!(render(&[]), "[\n]\n");
    }
}
