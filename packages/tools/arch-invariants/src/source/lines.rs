//! Byte offset to line number lookups over one text.

/// The newline offsets of a text: one scan, then a binary search per lookup (scanners reporting
/// one position use [`crate::line_of_offset`]).
pub struct LineIndex(Vec<usize>);

impl LineIndex {
    pub fn new(text: &str) -> Self {
        Self(text.bytes().enumerate().filter_map(|(i, b)| (b == b'\n').then_some(i)).collect())
    }

    /// 1-based line of byte `offset`.
    pub fn line_of(&self, offset: usize) -> usize {
        self.0.partition_point(|&nl| nl < offset) + 1
    }
}

#[cfg(test)]
mod tests {
    use super::LineIndex;

    #[test]
    fn agrees_with_line_of_offset_everywhere() {
        let text = "a\n\nbc\r\n\u{e9}d\n";
        let index = LineIndex::new(text);
        for offset in (0..=text.len()).filter(|&o| text.is_char_boundary(o)) {
            assert_eq!(index.line_of(offset), crate::line_of_offset(text, offset), "offset {offset}");
        }
    }
}
