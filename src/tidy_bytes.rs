//! Repair of invalid UTF-8 in archived URLs.
//!
//! Port of the Ruby gem's `tidy_bytes`: bytes that cannot be part of valid
//! UTF-8 are assumed to be Windows CP-1252 or ISO-8859-1 and are re-encoded.

/// Repairs `input` into a UTF-8 string.
///
/// Returns `None` when the bytes still are not valid UTF-8 after repair
/// (for example overlong encodings), mirroring the Ruby gem, which treats
/// such URLs as malformed.
#[must_use]
pub fn tidy_bytes(input: &[u8]) -> Option<String> {
    let mut repair = Repair::new(input);
    for index in 0..input.len() {
        repair.visit(index);
    }
    repair.finish()
}

/// CP-1252 characters for bytes `0x80..=0x9F`; `None` where undefined.
const CP1252: [Option<char>; 32] = [
    Some('\u{20AC}'),
    None,
    Some('\u{201A}'),
    Some('\u{0192}'),
    Some('\u{201E}'),
    Some('\u{2026}'),
    Some('\u{2020}'),
    Some('\u{2021}'),
    Some('\u{02C6}'),
    Some('\u{2030}'),
    Some('\u{0160}'),
    Some('\u{2039}'),
    Some('\u{0152}'),
    None,
    Some('\u{017D}'),
    None,
    None,
    Some('\u{2018}'),
    Some('\u{2019}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('\u{2022}'),
    Some('\u{2013}'),
    Some('\u{2014}'),
    Some('\u{02DC}'),
    Some('\u{2122}'),
    Some('\u{0161}'),
    Some('\u{203A}'),
    Some('\u{0153}'),
    None,
    Some('\u{017E}'),
    Some('\u{0178}'),
];
/// First byte of the CP-1252 table.
const CP1252_START: u8 = 0x80;
/// Last byte that is looked up in the CP-1252 table; above it is Latin-1.
const CP1252_END: u8 = 0x9F;

/// How a byte is treated while scanning.
enum ByteKind {
    Ascii,
    Continuation,
    /// Leading byte announcing this many continuation bytes.
    Lead(usize),
    Invalid,
}

fn classify(byte: u8) -> ByteKind {
    match byte {
        0x00..=0x7F => ByteKind::Ascii,
        0x80..=0xBF => ByteKind::Continuation,
        0xC0..=0xDF => ByteKind::Lead(1),
        0xE0..=0xEF => ByteKind::Lead(2),
        // Ruby flagged 0xF1..=0xF4 as "unused" too, which mangled valid
        // characters from U+40000 up; only 0xF5..=0xFF can never appear.
        0xF0..=0xF4 => ByteKind::Lead(3),
        _ => ByteKind::Invalid,
    }
}

/// Reinterprets a non ASCII byte as CP-1252, falling back to Latin-1.
fn tidy_byte(byte: u8) -> Option<char> {
    if (CP1252_START..=CP1252_END).contains(&byte) {
        CP1252[usize::from(byte - CP1252_START)]
    } else {
        Some(char::from(byte))
    }
}

/// Output for one input byte: kept as is, or replaced by a (maybe dropped) char.
#[derive(Clone, Copy)]
enum Cell {
    Raw(u8),
    Tidied(Option<char>),
}

/// Scanner state for one call to [`tidy_bytes`].
struct Repair<'a> {
    input: &'a [u8],
    cells: Vec<Cell>,
    pending: usize,
    last_lead: usize,
}

impl<'a> Repair<'a> {
    fn new(input: &'a [u8]) -> Self {
        Self {
            input,
            cells: input.iter().map(|&byte| Cell::Raw(byte)).collect(),
            pending: 0,
            last_lead: 0,
        }
    }

    fn visit(&mut self, index: usize) {
        match classify(self.input[index]) {
            ByteKind::Invalid => self.clean(index),
            ByteKind::Continuation if self.pending == 0 => self.clean(index),
            ByteKind::Continuation => self.pending -= 1,
            ByteKind::Ascii => self.abort_pending(index),
            ByteKind::Lead(continuations) => {
                self.abort_pending(index);
                if index + 1 == self.input.len() {
                    self.clean(index);
                } else {
                    self.pending = continuations;
                    self.last_lead = index;
                }
            }
        }
    }

    /// Cleans an incomplete sequence from its leading byte up to `end`.
    fn abort_pending(&mut self, end: usize) {
        if self.pending > 0 {
            (self.last_lead..end).for_each(|index| self.clean(index));
            self.pending = 0;
        }
    }

    fn clean(&mut self, index: usize) {
        self.cells[index] = Cell::Tidied(tidy_byte(self.input[index]));
    }

    fn finish(mut self) -> Option<String> {
        // Unlike Ruby, also repair a sequence truncated by the end of input.
        self.abort_pending(self.input.len());
        let mut bytes = Vec::with_capacity(self.cells.len());
        for cell in self.cells {
            match cell {
                Cell::Raw(byte) => bytes.push(byte),
                Cell::Tidied(Some(ch)) => {
                    bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                }
                Cell::Tidied(None) => {}
            }
        }
        String::from_utf8(bytes).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_is_unchanged() {
        assert_eq!(tidy_bytes(b"index.html").as_deref(), Some("index.html"));
    }

    #[test]
    fn empty_input_is_empty_string() {
        assert_eq!(tidy_bytes(b"").as_deref(), Some(""));
    }

    #[test]
    fn valid_utf8_is_unchanged() {
        let text = "wiki/Ä/€/日本";
        assert_eq!(tidy_bytes(text.as_bytes()).as_deref(), Some(text));
    }

    #[test]
    fn lone_cp1252_byte_becomes_utf8() {
        assert_eq!(tidy_bytes(&[b'a', 0x80, b'b']).as_deref(), Some("a€b"));
    }

    #[test]
    fn latin1_byte_becomes_utf8() {
        assert_eq!(
            tidy_bytes(&[b'c', b'a', b'f', 0xE9]).as_deref(),
            Some("café")
        );
    }

    #[test]
    fn undefined_cp1252_byte_is_dropped() {
        assert_eq!(tidy_bytes(&[b'a', 0x81, b'b']).as_deref(), Some("ab"));
    }

    #[test]
    fn interrupted_sequence_is_cleaned_backwards() {
        // 0xC3 expects one continuation byte but gets ASCII instead.
        assert_eq!(tidy_bytes(&[0xC3, b'x']).as_deref(), Some("Ãx"));
    }

    #[test]
    fn trailing_lead_byte_is_cleaned() {
        assert_eq!(tidy_bytes(&[b'a', 0xE9]).as_deref(), Some("aé"));
    }

    #[test]
    fn truncated_sequence_at_end_is_cleaned() {
        // Ruby returned nil here and dropped the URL; we repair it instead.
        assert_eq!(tidy_bytes(&[0xE2, 0x82]).as_deref(), Some("â‚"));
    }

    #[test]
    fn restricted_byte_is_cleaned() {
        assert_eq!(tidy_bytes(&[0xFF]).as_deref(), Some("ÿ"));
    }

    #[test]
    fn four_byte_characters_above_plane_three_are_kept() {
        let text = "\u{E0100}";
        assert_eq!(tidy_bytes(text.as_bytes()).as_deref(), Some(text));
    }

    #[test]
    fn overlong_encoding_is_rejected() {
        assert_eq!(tidy_bytes(&[0xC0, 0x80]), None);
    }
}
