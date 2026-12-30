//! Positions only exist at the protocol boundary. Line breaks are CR, LF or one CRLF.
use serde_json::{Value, json};
use std::ops::Range;

pub(crate) struct Text {
    pub source: String,
    starts: Vec<usize>,
    // Absolute byte and UTF-16 counts at sparse scalar boundaries. Converting thousands of
    // diagnostics from one minified line must not repeatedly scan the entire prefix.
    checkpoints: Vec<(usize, usize)>,
}

impl Text {
    pub fn new(source: String) -> Self {
        let mut starts = vec![0];
        let bytes = source.as_bytes();
        for (i, &byte) in bytes.iter().enumerate() {
            if byte == b'\n' || (byte == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                starts.push(i + 1);
            }
        }
        let mut checkpoints = Vec::new();
        if source.len() >= 256 {
            let mut last = 0;
            let mut units = 0;
            for (byte, c) in source.char_indices() {
                if byte - last >= 256 {
                    checkpoints.push((byte, units));
                    last = byte;
                }
                units += c.len_utf16();
            }
        }
        Self {
            source,
            starts,
            checkpoints,
        }
    }

    fn units(&self, byte: usize) -> usize {
        let n = self.checkpoints.partition_point(|&(b, _)| b <= byte);
        let (start, units) = n
            .checked_sub(1)
            .map(|i| self.checkpoints[i])
            .unwrap_or_default();
        units + self.source[start..byte].encode_utf16().count()
    }

    fn line(&self, row: usize) -> Option<Range<usize>> {
        let start = *self.starts.get(row)?;
        let end = self
            .starts
            .get(row + 1)
            .copied()
            .unwrap_or(self.source.len());
        let line = self.source.get(start..end)?.trim_end_matches(['\r', '\n']);
        Some(start..start + line.len())
    }

    pub fn offset(&self, pos: &Value) -> Option<usize> {
        let row = usize::try_from(pos["line"].as_u64()?).ok()?;
        let col = usize::try_from(pos["character"].as_u64()?).ok()?;
        let range = self.line(row)?;
        let target = self.units(range.start).saturating_add(col);
        if target >= self.units(range.end) {
            return Some(range.end);
        }
        let n = self.checkpoints.partition_point(|&(_, u)| u <= target);
        let (start, base) = n
            .checked_sub(1)
            .map(|i| self.checkpoints[i])
            .unwrap_or_default();
        let mut units = target - base;
        for (byte, c) in self.source.get(start..range.end)?.char_indices() {
            if units == 0 {
                return Some(start + byte);
            }
            units = units.checked_sub(c.len_utf16())?;
        }
        Some(range.end)
    }

    pub fn offsets(&self, range: &Value) -> Option<Range<usize>> {
        let start = self.offset(&range["start"])?;
        let end = self.offset(&range["end"])?;
        (start <= end).then_some(start..end)
    }

    fn position(&self, byte: usize) -> Value {
        let byte = self.source.floor_char_boundary(byte);
        let line = self
            .starts
            .partition_point(|start| *start <= byte)
            .saturating_sub(1);
        let range = self.line(line).unwrap_or_default();
        let character = self.units(byte.min(range.end)) - self.units(range.start);
        json!({"line":line,"character":character})
    }

    pub fn range(&self, span: &Range<usize>) -> Value {
        json!({"start":self.position(span.start),"end":self.position(span.end)})
    }

    /// Keep the previous snapshot until every change has been validated against its predecessor.
    pub fn changed(&self, changes: &[Value]) -> Option<Self> {
        if changes.is_empty() {
            return None;
        }
        if let [change] = changes {
            let replacement = change["text"].as_str()?;
            let Some(range) = change.get("range") else {
                if change.get("rangeLength").is_some()
                    || replacement.len() > crate::stdio::MAX_MESSAGE_BYTES
                {
                    return None;
                }
                return Some(Self::new(replacement.to_owned()));
            };
            let span = self.offsets(range)?;
            if let Some(length) = change.get("rangeLength")
                && usize::try_from(length.as_u64()?).ok()?
                    != self.units(span.end) - self.units(span.start)
            {
                return None;
            }
            if (self.source.len() - span.len()).saturating_add(replacement.len())
                > crate::stdio::MAX_MESSAGE_BYTES
            {
                return None;
            }
            let mut source =
                String::with_capacity(self.source.len() - span.len() + replacement.len());
            source.push_str(&self.source[..span.start]);
            source.push_str(replacement);
            source.push_str(&self.source[span.end..]);
            return Some(Self::new(source));
        }
        let mut rope = crate::rope::Rope::new(&self.source);
        for change in changes {
            let replacement = change["text"].as_str()?;
            let Some(range) = change.get("range") else {
                if change.get("rangeLength").is_some()
                    || replacement.len() > crate::stdio::MAX_MESSAGE_BYTES
                {
                    return None;
                }
                rope = crate::rope::Rope::new(replacement);
                continue;
            };
            let (span, utf16_len) = rope.offsets(range)?;
            if let Some(length) = change.get("rangeLength")
                && usize::try_from(length.as_u64()?).ok()? != utf16_len
            {
                return None;
            }
            if (rope.byte_len() - span.len()).saturating_add(replacement.len())
                > crate::stdio::MAX_MESSAGE_BYTES
            {
                return None;
            }
            rope.replace(span, replacement);
        }
        Some(Self::new(rope.into_string()))
    }
}
