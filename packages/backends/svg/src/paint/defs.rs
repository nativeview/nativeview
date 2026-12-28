//! Content-hashed, collision-safe, zero-steady-state-allocation `<defs>` registry.
//!
//! Every clip path, gradient, filter, mask, and glyph outline is hashed with `xxh64` over its
//! canonical serialized markup and deduplicated against the live `<defs>` buffer so identical
//! definitions emit once per document and warm re-exports allocate zero heap memory.

use core::fmt::Write as _;

use nativeview_hash::xxh64;
use rustc_hash::{FxHashMap, FxHashSet};

/// Category prefix for deduplicated `<defs>` identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum DefKind {
    /// `<clipPath id="cN">`
    Clip = 0,
    /// `<linearGradient id="gN">` / `<radialGradient id="gN">`
    Gradient = 1,
    /// `<filter id="fN">`
    Filter = 2,
    /// `<mask id="mN">`
    Mask = 3,
    /// `<path id="pN">` (glyph outline)
    Glyph = 4,
}

impl DefKind {
    #[inline]
    pub(crate) const fn prefix(self) -> char {
        match self {
            Self::Clip => 'c',
            Self::Gradient => 'g',
            Self::Filter => 'f',
            Self::Mask => 'm',
            Self::Glyph => 'p',
        }
    }
}

/// Stable identifier of one interned `<defs>` element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct DefId {
    pub(crate) kind: DefKind,
    pub(crate) index: u32,
}

impl DefId {
    /// Writes the scoped identifier (e.g. `{prefix}c0`, `{prefix}g3`, `{prefix}p1`) into `out`.
    #[inline]
    pub(crate) fn write_id(self, prefix: &str, out: &mut String) {
        out.push_str(prefix);
        out.push(self.kind.prefix());
        let _ = write!(out, "{}", self.index);
    }

    /// Writes `url(#<prefix><id>)` into `out`.
    #[inline]
    pub(crate) fn write_url(self, prefix: &str, out: &mut String) {
        out.push_str("url(#");
        self.write_id(prefix, out);
        out.push(')');
    }
}

struct DefEntry {
    kind: DefKind,
    tag_open: &'static str,
    id: u32,
    payload_start: usize,
    payload_end: usize,
    /// Next entry index in the collision chain, or `u32::MAX` at the end.
    next: u32,
}

/// Reusable `<defs>` staging buffer and open-chained `xxh64` deduplication table.
#[derive(Default)]
pub(crate) struct DefRegistry {
    buf: String,
    scratch: String,
    id_prefix: String,
    entries: Vec<DefEntry>,
    buckets: FxHashMap<u64, u32>,
    glyph_ids: FxHashMap<u64, u32>,
    raw_seen: FxHashSet<u64>,
    counts: [u32; 5],
}

impl DefRegistry {
    /// Clears all emitted definitions while preserving every backing heap allocation.
    pub(crate) fn clear(&mut self) {
        self.buf.clear();
        self.scratch.clear();
        self.entries.clear();
        self.buckets.clear();
        self.glyph_ids.clear();
        self.raw_seen.clear();
        self.counts = [0; 5];
    }

    /// Sets an XML-safe identifier prefix prepended to every `<defs>` ID in this document,
    /// reusing the internal buffer so warm re-exports allocate zero heap memory.
    pub(crate) fn set_id_prefix(&mut self, raw: &str) {
        self.id_prefix.clear();
        if raw.is_empty() {
            return;
        }
        for b in raw.bytes() {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                if self.id_prefix.is_empty() && !(b.is_ascii_alphabetic() || b == b'_') {
                    self.id_prefix.push('n');
                }
                self.id_prefix.push(b as char);
            }
        }
    }

    /// Sanitized document-level `<defs>` ID prefix (empty when unscoped).
    #[inline]
    pub(crate) fn id_prefix(&self) -> &str {
        &self.id_prefix
    }

    /// Returns `true` when no `<defs>` markup has been emitted.
    #[cfg(test)]
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Borrowed inner `<defs>` XML markup (without outer `<defs>` / `</defs>` tags).
    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        &self.buf
    }

    /// Interns `<{tag_open} id="{prefix}{kind}{N}"{payload}` by exact content hash + byte equality.
    ///
    /// `tag_open` must include the leading `<` and tag name (e.g. `"<clipPath"`,
    /// `"<linearGradient"`). `write_payload` writes everything following `id="..."`, including the
    /// rest of the opening tag, children, and closing tag.
    pub(crate) fn intern(
        &mut self,
        kind: DefKind,
        tag_open: &'static str,
        write_payload: impl FnOnce(&mut String),
    ) -> DefId {
        self.intern_with_prefix(kind, tag_open, |out, _| write_payload(out))
    }

    /// Like [`Self::intern`], also passing the sanitized document `id_prefix` to `write_payload`
    /// so nested definitions (such as `<mask>` referencing a `<linearGradient>`) can emit scoped
    /// `url(#...)` references without conflicting borrows.
    pub(crate) fn intern_with_prefix(
        &mut self,
        kind: DefKind,
        tag_open: &'static str,
        write_payload: impl FnOnce(&mut String, &str),
    ) -> DefId {
        self.scratch.clear();
        write_payload(&mut self.scratch, &self.id_prefix);
        let seed = ((kind as u64) << 32) ^ xxh64(tag_open.as_bytes(), 0x4445_4653);
        let hash = xxh64(self.scratch.as_bytes(), seed);

        let mut head = self.buckets.get(&hash).copied().unwrap_or(u32::MAX);
        while head != u32::MAX {
            let entry = &self.entries[head as usize];
            if entry.kind == kind
                && entry.tag_open == tag_open
                && &self.buf[entry.payload_start..entry.payload_end] == self.scratch.as_str()
            {
                return DefId {
                    kind,
                    index: entry.id,
                };
            }
            head = entry.next;
        }

        let slot = kind as usize;
        let id = self.counts[slot];
        self.counts[slot] = id.wrapping_add(1);

        self.buf.push_str(tag_open);
        self.buf.push_str(" id=\"");
        self.buf.push_str(&self.id_prefix);
        self.buf.push(kind.prefix());
        let _ = write!(self.buf, "{id}\"");
        let payload_start = self.buf.len();
        self.buf.push_str(&self.scratch);
        let payload_end = self.buf.len();

        let prev_head = self.buckets.get(&hash).copied().unwrap_or(u32::MAX);
        let entry_idx = self.entries.len() as u32;
        self.entries.push(DefEntry {
            kind,
            tag_open,
            id,
            payload_start,
            payload_end,
            next: prev_head,
        });
        self.buckets.insert(hash, entry_idx);

        DefId { kind, index: id }
    }

    /// Interns a glyph outline `<path id="{prefix}pN" d="..."/>` keyed by `outline_key` (`xxh64` of
    /// `(font_id, glyph_id, font_weight, variations)`). Emits directly into `<defs>` on first
    /// occurrence and returns in O(1) with zero formatting on subsequent uses.
    pub(crate) fn intern_glyph(
        &mut self,
        outline_key: u64,
        write_d: impl FnOnce(&mut String),
    ) -> DefId {
        if let Some(&index) = self.glyph_ids.get(&outline_key) {
            return DefId {
                kind: DefKind::Glyph,
                index,
            };
        }
        let slot = DefKind::Glyph as usize;
        let id = self.counts[slot];
        self.counts[slot] = id.wrapping_add(1);
        self.buf.push_str("<path id=\"");
        self.buf.push_str(&self.id_prefix);
        self.buf.push('p');
        let _ = write!(self.buf, "{id}\" d=\"");
        write_d(&mut self.buf);
        self.buf.push_str("\"/>");
        self.glyph_ids.insert(outline_key, id);
        DefId {
            kind: DefKind::Glyph,
            index: id,
        }
    }

    /// Emits a raw plugin `<defs>` block once per `content_key`, avoiding duplicate IDs when the
    /// same vector picture or resource is drawn multiple times in one document.
    pub(crate) fn emit_raw_once(&mut self, content_key: u64, write: impl FnOnce(&mut String)) {
        if self.raw_seen.insert(content_key) {
            write(&mut self.buf);
        }
    }
}
