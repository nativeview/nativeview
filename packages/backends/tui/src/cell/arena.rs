//! Per-frame cleared arenas for overlong grapheme clusters (`> 12` UTF-8 bytes) and OSC 8 URIs.
//!
//! Common graphemes (ASCII, Latin, box-drawing, CJK, standard emoji `<= 12` UTF-8 bytes) stay
//! inline inside [`GlyphRef`] so the arena remains empty and zero-alloc in steady state.

/// Maximum UTF-8 byte length stored inline inside [`GlyphRef`].
pub const INLINE_GLYPH_MAX_BYTES: usize = 12;

const ARENA_TAG: u8 = 0xFF;

/// Fixed-size `Copy` grapheme reference (14 bytes, zero heap pointers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphRef {
    /// `0..=12` = inline UTF-8 byte length; `0xFF` = stored in [`GraphemeArena`].
    len_tag: u8,
    /// Terminal display column width (`0` for continuation/empty, `1` normal, `2` wide).
    width: u8,
    /// Inline UTF-8 bytes (`[..len_tag]`) or `(offset: u32, len: u32)` little-endian when arena-backed.
    data: [u8; INLINE_GLYPH_MAX_BYTES],
}

impl Default for GlyphRef {
    #[inline]
    fn default() -> Self {
        Self::BLANK
    }
}

impl GlyphRef {
    /// Single ASCII space (`" "`, display width 1).
    pub const BLANK: Self = {
        let mut data = [0u8; INLINE_GLYPH_MAX_BYTES];
        data[0] = b' ';
        Self {
            len_tag: 1,
            width: 1,
            data,
        }
    };

    /// Empty continuation placeholder for the trailing column of a width-2 grapheme.
    pub const CONTINUATION: Self = Self {
        len_tag: 0,
        width: 0,
        data: [0u8; INLINE_GLYPH_MAX_BYTES],
    };

    /// Constructs an inline [`GlyphRef`] from a single ASCII byte.
    #[inline]
    pub const fn from_ascii(byte: u8) -> Self {
        let mut data = [0u8; INLINE_GLYPH_MAX_BYTES];
        data[0] = byte;
        Self {
            len_tag: 1,
            width: 1,
            data,
        }
    }

    /// Constructs an inline [`GlyphRef`] from a single Unicode scalar value and display width.
    #[inline]
    pub fn from_char(ch: char, width: u8) -> Self {
        let mut data = [0u8; INLINE_GLYPH_MAX_BYTES];
        let s = ch.encode_utf8(&mut data);
        Self {
            len_tag: s.len() as u8,
            width,
            data,
        }
    }

    /// Terminal display width (`0`, `1`, or `2`).
    #[inline]
    pub const fn width(self) -> u8 {
        self.width
    }

    /// Returns `true` when this glyph is backed by [`GraphemeArena`] instead of inline bytes.
    #[inline]
    pub const fn is_arena_backed(self) -> bool {
        self.len_tag == ARENA_TAG
    }

    /// Returns the inline UTF-8 string slice, or `None` if arena-backed.
    #[inline]
    pub fn inline_str(&self) -> Option<&str> {
        if self.len_tag == ARENA_TAG {
            return None;
        }
        let len = (self.len_tag as usize).min(INLINE_GLYPH_MAX_BYTES);
        core::str::from_utf8(&self.data[..len]).ok()
    }

    #[inline]
    fn arena_span(self) -> (usize, usize) {
        let off = u32::from_le_bytes([self.data[0], self.data[1], self.data[2], self.data[3]]);
        let len = u32::from_le_bytes([self.data[4], self.data[5], self.data[6], self.data[7]]);
        (off as usize, len as usize)
    }
}

/// Per-frame cleared string arena holding graphemes longer than [`INLINE_GLYPH_MAX_BYTES`].
#[derive(Debug, Default)]
pub struct GraphemeArena {
    buf: String,
}

impl Clone for GraphemeArena {
    fn clone(&self) -> Self {
        Self {
            buf: self.buf.clone(),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        self.buf.clone_from(&source.buf);
    }
}

impl GraphemeArena {
    /// Clears all stored graphemes in place while retaining capacity (zero allocations).
    #[inline]
    pub fn clear(&mut self) {
        self.buf.clear();
    }

    /// Stores `grapheme` inline when `<= 12` UTF-8 bytes, otherwise appends it to the arena.
    #[inline]
    pub fn store(&mut self, grapheme: &str, width: u8) -> GlyphRef {
        let bytes = grapheme.as_bytes();
        if bytes.len() <= INLINE_GLYPH_MAX_BYTES {
            let mut data = [0u8; INLINE_GLYPH_MAX_BYTES];
            data[..bytes.len()].copy_from_slice(bytes);
            GlyphRef {
                len_tag: bytes.len() as u8,
                width,
                data,
            }
        } else {
            let off = self.buf.len() as u32;
            self.buf.push_str(grapheme);
            let len = bytes.len() as u32;
            let mut data = [0u8; INLINE_GLYPH_MAX_BYTES];
            data[0..4].copy_from_slice(&off.to_le_bytes());
            data[4..8].copy_from_slice(&len.to_le_bytes());
            GlyphRef {
                len_tag: ARENA_TAG,
                width,
                data,
            }
        }
    }

    /// Resolves `glyph` back to its UTF-8 string slice.
    #[inline]
    pub fn resolve<'a>(&'a self, glyph: &'a GlyphRef) -> &'a str {
        if let Some(s) = glyph.inline_str() {
            return s;
        }
        let (off, len) = glyph.arena_span();
        self.buf.get(off..off.saturating_add(len)).unwrap_or(" ")
    }
}

/// Per-frame cleared interned URI table for OSC 8 cells (`uri_id == 0` means no URI).
#[derive(Debug, Default)]
pub struct UriTable {
    buf: String,
    spans: Vec<(u32, u32)>,
}

impl Clone for UriTable {
    fn clone(&self) -> Self {
        Self {
            buf: self.buf.clone(),
            spans: self.spans.clone(),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        self.buf.clone_from(&source.buf);
        self.spans.clone_from(&source.spans);
    }
}

impl UriTable {
    /// Clears all interned URIs in place while retaining backing capacity (zero allocations).
    #[inline]
    pub fn clear(&mut self) {
        self.buf.clear();
        self.spans.clear();
    }

    /// Interns `uri` and returns its 1-based `uri_id` (`0` when `uri` is empty, contains Unicode
    /// C0/C1 control characters that could break OSC 8 framing, or the table is full).
    pub fn intern(&mut self, uri: &str) -> u16 {
        if uri.is_empty() || uri.chars().any(char::is_control) {
            return 0;
        }
        for (idx, &(off, len)) in self.spans.iter().enumerate() {
            let start = off as usize;
            let end = start.saturating_add(len as usize);
            if self.buf.get(start..end) == Some(uri) {
                return (idx + 1) as u16;
            }
        }
        if self.spans.len() >= usize::from(u16::MAX) {
            return 0;
        }
        let off = self.buf.len() as u32;
        self.buf.push_str(uri);
        self.spans.push((off, uri.len() as u32));
        self.spans.len() as u16
    }

    /// Resolves a 1-based `uri_id` (`0` returns `None`).
    #[inline]
    pub fn get(&self, uri_id: u16) -> Option<&str> {
        if uri_id == 0 {
            return None;
        }
        let &(off, len) = self.spans.get(usize::from(uri_id - 1))?;
        let start = off as usize;
        self.buf.get(start..start.saturating_add(len as usize))
    }
}
