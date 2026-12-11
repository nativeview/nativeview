//! Per-frame cleared arenas for overlong grapheme clusters (`> 12` UTF-8 bytes) and OSC 8 URIs.
//!
//! Common graphemes (ASCII, Latin, box-drawing, CJK, standard emoji `<= 12` UTF-8 bytes) stay
//! inline inside [`GlyphRef`] so the arena remains empty and zero-alloc in steady state.

/// Maximum UTF-8 byte length stored inline inside [`GlyphRef`].
pub const INLINE_GLYPH_MAX_BYTES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum GlyphRepr {
    Inline {
        width: u8,
        len: u8,
        bytes: [u8; INLINE_GLYPH_MAX_BYTES],
    },
    Arena {
        width: u8,
        off: u32,
        len: u32,
    },
}

/// Fixed-size `Copy` grapheme reference (16 bytes, zero heap pointers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphRef {
    repr: GlyphRepr,
}

const _: () = assert!(core::mem::size_of::<GlyphRef>() <= 16);

impl Default for GlyphRef {
    #[inline]
    fn default() -> Self {
        Self::BLANK
    }
}

impl GlyphRef {
    /// Single ASCII space (`" "`, display width 1).
    pub const BLANK: Self = {
        let mut bytes = [0u8; INLINE_GLYPH_MAX_BYTES];
        bytes[0] = b' ';
        Self {
            repr: GlyphRepr::Inline {
                width: 1,
                len: 1,
                bytes,
            },
        }
    };

    /// Empty continuation placeholder for the trailing column of a width-2 grapheme.
    pub const CONTINUATION: Self = Self {
        repr: GlyphRepr::Inline {
            width: 0,
            len: 0,
            bytes: [0u8; INLINE_GLYPH_MAX_BYTES],
        },
    };

    /// Constructs an inline [`GlyphRef`] from a single ASCII byte (`byte < 0x80`; non-ASCII bytes
    /// are replaced with `'?'` so inline UTF-8 invariants always hold).
    #[inline]
    pub const fn from_ascii(byte: u8) -> Self {
        let safe = if byte < 0x80 { byte } else { b'?' };
        let mut bytes = [0u8; INLINE_GLYPH_MAX_BYTES];
        bytes[0] = safe;
        Self {
            repr: GlyphRepr::Inline {
                width: 1,
                len: 1,
                bytes,
            },
        }
    }

    /// Constructs an inline [`GlyphRef`] from a single Unicode scalar value and display width.
    #[inline]
    pub fn from_char(ch: char, width: u8) -> Self {
        let mut bytes = [0u8; INLINE_GLYPH_MAX_BYTES];
        let len = ch.encode_utf8(&mut bytes).len() as u8;
        Self {
            repr: GlyphRepr::Inline { width, len, bytes },
        }
    }

    /// Terminal display width (`0`, `1`, or `2`).
    #[inline]
    pub const fn width(self) -> u8 {
        match self.repr {
            GlyphRepr::Inline { width, .. } | GlyphRepr::Arena { width, .. } => width,
        }
    }

    /// Returns `true` when this glyph is backed by [`GraphemeArena`] instead of inline bytes.
    #[inline]
    pub const fn is_arena_backed(self) -> bool {
        matches!(self.repr, GlyphRepr::Arena { .. })
    }

    /// Returns the inline UTF-8 string slice, or `None` if arena-backed.
    #[inline]
    pub fn inline_str(&self) -> Option<&str> {
        match &self.repr {
            GlyphRepr::Inline { len, bytes, .. } => {
                let n = usize::from(*len).min(INLINE_GLYPH_MAX_BYTES);
                core::str::from_utf8(&bytes[..n]).ok()
            }
            GlyphRepr::Arena { .. } => None,
        }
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
        let src = grapheme.as_bytes();
        if src.len() <= INLINE_GLYPH_MAX_BYTES {
            let mut bytes = [0u8; INLINE_GLYPH_MAX_BYTES];
            bytes[..src.len()].copy_from_slice(src);
            GlyphRef {
                repr: GlyphRepr::Inline {
                    width,
                    len: src.len() as u8,
                    bytes,
                },
            }
        } else {
            let off = self.buf.len() as u32;
            self.buf.push_str(grapheme);
            let len = src.len() as u32;
            GlyphRef {
                repr: GlyphRepr::Arena { width, off, len },
            }
        }
    }

    /// Resolves `glyph` back to its UTF-8 string slice.
    #[inline]
    pub fn resolve<'a>(&'a self, glyph: &'a GlyphRef) -> &'a str {
        match &glyph.repr {
            GlyphRepr::Inline { len, bytes, .. } => {
                let n = usize::from(*len).min(INLINE_GLYPH_MAX_BYTES);
                core::str::from_utf8(&bytes[..n]).unwrap_or(" ")
            }
            GlyphRepr::Arena { off, len, .. } => {
                let start = *off as usize;
                self.buf
                    .get(start..start.saturating_add(*len as usize))
                    .unwrap_or(" ")
            }
        }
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
