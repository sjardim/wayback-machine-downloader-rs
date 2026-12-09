//! URL filters for `--only` and `--exclude`.
//!
//! A filter written as `/pattern/flags` or `%r{pattern}flags` is a regular
//! expression. Anything else is a case insensitive substring match, exactly
//! like the Ruby gem's `to_regex` helper.

use regex::{Regex, RegexBuilder};

use crate::{Error, Result};

/// Flags accepted after the closing delimiter (Ruby syntax).
const INLINE_FLAGS: &str = "imxnesu";
/// Opening and closing delimiters that mark a regex literal, checked in order.
const DELIMITERS: [(&str, &str); 2] = [("%r{", "}"), ("/", "/")];

/// A compiled `--only` or `--exclude` filter.
#[derive(Debug, Clone)]
pub enum Filter {
    /// Case insensitive substring match; the needle is stored lowercased.
    Substring(String),
    /// Regular expression match.
    Pattern(Regex),
}

impl Filter {
    /// Parses a raw filter string.
    ///
    /// # Errors
    /// Returns [`Error::InvalidFilter`] when the input looks like a regex
    /// literal but does not compile.
    pub fn parse(raw: &str) -> Result<Self> {
        match RegexLiteral::split(raw) {
            Some(literal) => literal.compile(raw).map(Self::Pattern),
            None => Ok(Self::Substring(raw.to_lowercase())),
        }
    }

    /// Returns `true` when `url` satisfies the filter.
    #[must_use]
    pub fn matches(&self, url: &str) -> bool {
        match self {
            Self::Substring(needle) => url.to_lowercase().contains(needle),
            Self::Pattern(regex) => regex.is_match(url),
        }
    }
}

/// The parts of a `/body/flags` literal.
struct RegexLiteral<'a> {
    body: &'a str,
    flags: &'a str,
}

impl<'a> RegexLiteral<'a> {
    /// Splits `raw` into body and flags, or `None` if it is not a literal.
    fn split(raw: &'a str) -> Option<Self> {
        let (open, close) = DELIMITERS.iter().find(|(open, _)| raw.starts_with(open))?;
        let rest = &raw[open.len()..];
        let close_at = rest.rfind(close)?;
        let literal = Self {
            body: &rest[..close_at],
            flags: &rest[close_at + close.len()..],
        };
        // Ruby's `(.*)` does not cross newlines, so such input stays literal text.
        let is_valid = literal
            .flags
            .chars()
            .all(|flag| INLINE_FLAGS.contains(flag))
            && !literal.body.contains('\n');
        is_valid.then_some(literal)
    }

    /// Compiles the literal, translating Ruby flags to `regex` options.
    fn compile(&self, raw: &str) -> Result<Regex> {
        RegexBuilder::new(&self.body.replace(r"\/", "/"))
            .case_insensitive(self.flags.contains('i'))
            // Ruby's `m` means "dot matches newline", not multi line anchors.
            .dot_matches_new_line(self.flags.contains('m'))
            .ignore_whitespace(self.flags.contains('x'))
            .build()
            .map_err(|source| Error::InvalidFilter {
                pattern: raw.to_owned(),
                source: Box::new(source),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> Filter {
        Filter::parse(raw).expect("filter should parse")
    }

    #[test]
    fn plain_text_is_case_insensitive_substring() {
        let filter = parse("Menu.HTML");
        assert!(matches!(filter, Filter::Substring(_)));
        assert!(filter.matches("http://example.com/menu.html"));
        assert!(!filter.matches("http://example.com/index.html"));
    }

    #[test]
    fn slash_delimited_text_is_regex() {
        let filter = parse(r"/\.(gif|je?pg|bmp)$/");
        assert!(matches!(filter, Filter::Pattern(_)));
        assert!(filter.matches("http://a.com/x.jpg"));
        assert!(!filter.matches("http://a.com/x.JPG"));
    }

    #[test]
    fn i_flag_makes_regex_case_insensitive() {
        assert!(parse(r"/\.(gif|je?pg|bmp)$/i").matches("http://a.com/x.JPG"));
    }

    #[test]
    fn percent_r_delimiters_are_regex() {
        let filter = parse("%r{^http://a\\.com/[0-9]+$}");
        assert!(filter.matches("http://a.com/123"));
        assert!(!filter.matches("http://a.com/abc"));
    }

    #[test]
    fn escaped_slash_inside_regex_is_unescaped() {
        assert!(parse(r"/a\/b/").matches("http://x.com/a/b"));
    }

    #[test]
    fn m_flag_lets_dot_match_newline() {
        assert!(parse("/a.b/m").matches("a\nb"));
        assert!(!parse("/a.b/").matches("a\nb"));
    }

    #[test]
    fn unknown_trailing_chars_fall_back_to_substring() {
        let filter = parse("/images/z");
        assert!(matches!(filter, Filter::Substring(_)));
        assert!(filter.matches("http://a.com/images/zoo.png"));
    }

    #[test]
    fn lone_slash_is_substring() {
        assert!(matches!(parse("/"), Filter::Substring(_)));
    }

    #[test]
    fn invalid_regex_is_an_error() {
        let error = Filter::parse("/(unclosed/").unwrap_err();
        assert!(matches!(error, Error::InvalidFilter { .. }));
    }
}
