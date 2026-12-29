//! Identifier validation, canonical `Key64` hashing, short-name table iteration, directional icon
//! heuristics, and bounded Levenshtein typo suggestions for binary word packs.

use nativeview_abi::codec::ByteReader;
use nativeview_abi::{Key64, Xxh64Hasher};

use super::{read_raw_index_entry_bytes, RawPackIndexEntry, PACK_INDEX_ENTRY_BYTES};

/// Maximum byte length of a single short item name (`128`).
pub const MAX_PACK_NAME_BYTES: usize = 128;

/// Zero-cost byte length of a binary word-pack short-name section.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamesByteLen(pub usize);

/// Compact section descriptor for iterating a pack's short-name table.
#[derive(Debug, Clone, Copy)]
pub struct PackNamesSpan {
    /// Byte offset of the sorted index table.
    pub index_offset: u32,
    /// Number of items in the pack.
    pub item_count: u32,
    /// Whether the short-name table is present.
    pub has_names: bool,
    /// Byte offset of the short-name table.
    pub names_offset: u32,
    /// Byte length of the short-name table.
    pub names_len: NamesByteLen,
}

impl PackNamesSpan {
    /// Constructs a [`PackNamesSpan`] from pack header offsets and lengths.
    #[inline]
    #[must_use]
    pub const fn new(
        index_offset: u32,
        item_count: u32,
        has_names: bool,
        names_offset: u32,
        names_len: usize,
    ) -> Self {
        Self {
            index_offset,
            item_count,
            has_names,
            names_offset,
            names_len: NamesByteLen(names_len),
        }
    }
}

/// Pack header layout fields needed to construct a [`PackNamesSpan`].
pub trait WordPackHeaderLayout {
    /// Byte offset of the sorted index table.
    fn index_offset(&self) -> u32;
    /// Number of items in the pack.
    fn item_count(&self) -> u32;
    /// Whether the short-name table is present.
    fn has_names(&self) -> bool;
    /// Byte offset of the short-name table.
    fn names_offset(&self) -> u32;
    /// Byte length of the short-name table.
    fn names_len_usize(&self) -> usize;

    /// Builds the [`PackNamesSpan`] for this pack header.
    #[inline]
    fn names_span(&self) -> PackNamesSpan {
        PackNamesSpan::new(
            self.index_offset(),
            self.item_count(),
            self.has_names(),
            self.names_offset(),
            self.names_len_usize(),
        )
    }
}

/// Validates one identifier segment (`prefix` or `name`): non-empty ASCII `[a-z0-9_.-]`, up to
/// [`MAX_PACK_NAME_BYTES`] bytes, never containing `/` or `\`.
#[inline]
#[must_use]
pub const fn is_valid_pack_segment(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_PACK_NAME_BYTES {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let valid = b.is_ascii_lowercase()
            || b.is_ascii_digit()
            || b == b'-'
            || b == b'_'
            || b == b'.';
        if !valid {
            return false;
        }
        i += 1;
    }
    true
}

/// Splits a canonical `"<prefix>:<name>"` pack item identifier into `(prefix, name)`.
///
/// Rejects empty prefixes, empty names, uppercase characters, whitespace, and path separators.
#[inline]
#[must_use]
pub fn split_pack_id(id: &str) -> Option<(&str, &str)> {
    let (prefix, name) = id.split_once(':')?;
    if !is_valid_pack_segment(prefix) || !is_valid_pack_segment(name) {
        return None;
    }
    Some((prefix, name))
}

/// Canonical `Key64` (`const fn xxh64`) for a full `"<prefix>:<name>"` identifier.
#[inline]
#[must_use]
pub const fn pack_key(full_id: &str) -> Key64 {
    Key64::of(full_id)
}

/// Canonical `Key64` (`const fn xxh64`) for a `(prefix, name)` pair without allocating.
#[inline]
#[must_use]
pub const fn pack_key_parts(prefix: &str, name: &str) -> Key64 {
    let mut h = Xxh64Hasher::new(0);
    h.update(prefix.as_bytes());
    h.update(b":");
    h.update(name.as_bytes());
    Key64(h.digest())
}

/// Heuristic for directional icon names (arrows, chevrons, undo/redo, reply/forward, login/logout,
/// indent/outdent, media transport) that should default to RTL mirroring.
#[must_use]
pub fn is_directional_icon_name(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "arrow-left",
        "arrow-right",
        "chevron-left",
        "chevron-right",
        "chevrons-left",
        "chevrons-right",
        "corner-up-left",
        "corner-up-right",
        "corner-down-left",
        "corner-down-right",
        "undo",
        "redo",
        "undo-2",
        "redo-2",
        "reply",
        "reply-all",
        "forward",
        "log-in",
        "log-out",
        "sign-in",
        "sign-out",
        "external-link",
        "indent",
        "outdent",
        "send",
        "step-back",
        "step-forward",
        "skip-back",
        "skip-forward",
        "rewind",
        "fast-forward",
    ];
    if EXACT.contains(&name) {
        return true;
    }
    const SUFFIXES: &[&str] = &[
        "-left",
        "-right",
        "-back",
        "-forward",
        "-previous",
        "-next",
        "-prev",
        "-indent",
        "-outdent",
    ];
    SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

/// Reads a single short name at `name_offset` inside `names_bytes`.
#[inline]
#[must_use]
pub fn read_pack_name_at(names_bytes: &[u8], name_offset: u32) -> Option<&str> {
    let slice = names_bytes.get(name_offset as usize..)?;
    let mut r = ByteReader::new(slice);
    let name = r.read_str_u16(MAX_PACK_NAME_BYTES).ok()?;
    (!name.is_empty()).then_some(name)
}

/// Iterates over every `(short_name, E)` in a validated pack byte slice.
pub fn iter_pack_names_typed<'a, E: From<RawPackIndexEntry> + 'a>(
    bytes: &'a [u8],
    span: PackNamesSpan,
) -> impl Iterator<Item = (&'a str, E)> + 'a {
    let names = if span.has_names {
        let start = span.names_offset as usize;
        start
            .checked_add(span.names_len.0)
            .and_then(|end| bytes.get(start..end))
            .unwrap_or(&[])
    } else {
        &[]
    };
    let count = if span.has_names && !names.is_empty() {
        span.item_count as usize
    } else {
        0
    };
    let base = span.index_offset as usize;
    (0..count).filter_map(move |i| {
        let off = i
            .checked_mul(PACK_INDEX_ENTRY_BYTES)
            .and_then(|o| base.checked_add(o))?;
        let entry = read_raw_index_entry_bytes(bytes, off)?;
        let name = read_pack_name_at(names, entry.name_offset)?;
        Some((name, E::from(entry)))
    })
}

/// Collects every short name from a `(name, entry)` iterator into an owned `Vec<String>`.
#[must_use]
pub fn collect_pack_names<'a, E>(iter: impl Iterator<Item = (&'a str, E)>) -> Vec<String> {
    iter.map(|(name, _)| name.to_owned()).collect()
}

/// Bounded Levenshtein edit distance returning `None` when distance exceeds `max_dist` (zero heap
/// allocations up to [`MAX_PACK_NAME_BYTES`]).
#[must_use]
pub fn edit_distance_bounded(a: &[u8], b: &[u8], max_dist: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max_dist {
        return None;
    }
    let cols = b.len() + 1;
    let mut prev = [0usize; MAX_PACK_NAME_BYTES + 1];
    let mut curr = [0usize; MAX_PACK_NAME_BYTES + 1];
    if cols > prev.len() {
        return None;
    }
    for (j, slot) in prev[..cols].iter_mut().enumerate() {
        *slot = j;
    }
    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        let mut row_min = curr[0];
        for (j, &cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            let v = (prev[j + 1] + 1).min(curr[j] + 1).min(sub);
            curr[j + 1] = v;
            row_min = row_min.min(v);
        }
        if row_min > max_dist {
            return None;
        }
        prev[..cols].copy_from_slice(&curr[..cols]);
    }
    (prev[b.len()] <= max_dist).then_some(prev[b.len()])
}

/// Returns up to `limit` closest short names to `query` (Levenshtein distance <= 3), deterministically
/// ordered by `(distance, name)` using bounded top-`k` insertion.
#[must_use]
pub fn suggest_pack_names<'a>(
    names: impl Iterator<Item = &'a str>,
    query: &str,
    limit: usize,
) -> Vec<&'a str> {
    if limit == 0 {
        return Vec::new();
    }
    let mut top: Vec<(usize, &'a str)> = Vec::with_capacity(limit.min(16));
    let query_bytes = query.as_bytes();
    for name in names {
        let Some(d) = edit_distance_bounded(query_bytes, name.as_bytes(), 3) else {
            continue;
        };
        let cand = (d, name);
        if top.len() == limit && top.last().is_some_and(|last| cand >= *last) {
            continue;
        }
        let pos = top.partition_point(|item| *item < cand);
        if top.len() == limit {
            top.pop();
        }
        top.insert(pos, cand);
    }
    top.into_iter().map(|(_, n)| n).collect()
}

/// Returns up to `limit` closest short names in `(bytes, span)` to `query` (Levenshtein `<= 3`).
#[must_use]
pub fn suggest_pack_names_in<'a>(
    bytes: &'a [u8],
    span: PackNamesSpan,
    query: &str,
    limit: usize,
) -> Vec<&'a str> {
    if !span.has_names {
        return Vec::new();
    }
    suggest_pack_names(
        iter_pack_names_typed::<RawPackIndexEntry>(bytes, span).map(|(n, _)| n),
        query,
        limit,
    )
}
