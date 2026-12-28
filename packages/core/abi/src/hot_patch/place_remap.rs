//! Compact source place-remap table sent across Tier-2 rebuilds so `StateSlab` Frame-0 hydration
//! preserves reactive signal state when source lines or columns shift.
//!
//! `PlaceRemap` is only decoded and consulted during Frame-0 snapshot hydration (zero steady-state
//! reads/writes overhead and zero steady-state allocations after `finish_frame_zero`).

use nativeview_codec::{ByteReader, ByteSink, CodecError, NvDecode, NvEncode};
use nativeview_hash::xxh64;

/// Magic bytes prefixing every `StateSlab` snapshot (`"NVSS"`).
pub const STATE_SNAPSHOT_MAGIC: [u8; 4] = *b"NVSS";
/// `StateSlab` snapshot format version.
pub const STATE_SNAPSHOT_VERSION: u32 = 2;
/// Fixed snapshot file header length in bytes (`magic + version + slot_count + words_len + bytes_len + checksum`).
pub const STATE_SNAPSHOT_HEADER_BYTES: usize = 28;
/// Encoded size of one `SlotHeader` record in bytes.
pub const STATE_SLOT_HEADER_BYTES: usize = 28;
/// Slot flag: slot is currently occupied by a live signal.
pub const STATE_SLOT_LIVE: u32 = 1 << 0;
/// Slot flag: explicitly tagged for cold disk persistence (`.persist("key")`).
pub const STATE_SLOT_PERSIST: u32 = 1 << 1;
/// Slot flag: transient state skipped by cold disk persistence (`.volatile()`).
pub const STATE_SLOT_VOLATILE: u32 = 1 << 2;
/// Slot flag: payload lives in `bytes` pool instead of `words` pool.
pub const STATE_SLOT_STORAGE_BYTES: u32 = 1 << 3;
/// Non-live metadata header flag used for scope/place-remap metadata records inside `NVSS` v2.
pub const STATE_SLOT_SCOPE_META: u32 = 1 << 4;

/// Deterministic `type_tag` for the non-live `NVSS` v2 metadata header carrying an encoded
/// [`PlaceRemap`] inside a hot-reload state snapshot (v2 includes line-level [`PlaceMove`]s).
pub const PLACE_REMAP_META_TAG: u64 = xxh64(b"nv.state.place_remap.v2", 0);

const SLOT_REMAP_META_FLAGS: u32 = STATE_SLOT_SCOPE_META | STATE_SLOT_STORAGE_BYTES;

/// One contiguous edit hunk in a source file, pairing its range in the old build with its range in
/// the new build (all line and column numbers are 1-based, using rustc display-width columns
/// matching [`core::panic::Location::column`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceHunk {
    /// 1-based start line in the new build.
    pub new_start_line: u32,
    /// 1-based start column (rustc display width) in the new build.
    pub new_start_col: u32,
    /// 1-based end line in the new build.
    pub new_end_line: u32,
    /// 1-based end column (rustc display width) in the new build.
    pub new_end_col: u32,
    /// 1-based start line in the old build.
    pub old_start_line: u32,
    /// 1-based start column (rustc display width) in the old build.
    pub old_start_col: u32,
    /// 1-based end line in the old build.
    pub old_end_line: u32,
    /// 1-based end column (rustc display width) in the old build.
    pub old_end_col: u32,
}

impl NvEncode for PlaceHunk {
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        w.put_u32(self.new_start_line)?;
        w.put_u32(self.new_start_col)?;
        w.put_u32(self.new_end_line)?;
        w.put_u32(self.new_end_col)?;
        w.put_u32(self.old_start_line)?;
        w.put_u32(self.old_start_col)?;
        w.put_u32(self.old_end_line)?;
        w.put_u32(self.old_end_col)
    }
}

impl NvDecode for PlaceHunk {
    const MIN_ENCODED_BYTES: usize = 32;

    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            new_start_line: r.read_u32()?,
            new_start_col: r.read_u32()?,
            new_end_line: r.read_u32()?,
            new_end_col: r.read_u32()?,
            old_start_line: r.read_u32()?,
            old_start_col: r.read_u32()?,
            old_end_line: r.read_u32()?,
            old_end_col: r.read_u32()?,
        })
    }
}

/// One line-level moved source segment pairing a column range on `new_line` in the new build back
/// to `old_line` in the old build (1-based rustc display-width columns matching
/// [`core::panic::Location::column`]).
///
/// Checked before [`PlaceHunk`] entries so structural moves (swaps, wraps, unwraps) whose
/// surrounding diff looks like a replacement hunk still preserve reactive signal and scope keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_codec::NvCodec)]
pub struct PlaceMove {
    /// 1-based line in the new build.
    pub new_line: u32,
    /// Inclusive 1-based start column on `new_line`.
    pub new_col_from: u32,
    /// Inclusive 1-based end column on `new_line`.
    pub new_col_to: u32,
    /// 1-based line in the old build.
    pub old_line: u32,
    /// Signed column shift (`new_col - old_col`), so `old_col = new_col - col_delta`.
    pub col_delta: i32,
}

/// Ordered, non-overlapping edit hunks and line-level moved segments for one source file between
/// two builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePlaceRemap {
    /// Workspace-relative file path (using `/`), matching `core::panic::Location::file()`.
    pub file: String,
    /// Edit hunks sorted ascending by `(new_start_line, new_start_col)`.
    pub hunks: Vec<PlaceHunk>,
    /// Line-level moved segments checked before `hunks` (wins over overlapping replacement hunks).
    pub moves: Vec<PlaceMove>,
    /// When `true`, the file was modified while the base build was running so the compiled text
    /// of the running build is unknown. Callsite-keyed signals in this file reset cleanly to their
    /// defaults (`RemappedPlace::Replaced`) rather than risking swapping values across signals.
    pub ambiguous: bool,
}

impl FilePlaceRemap {
    /// Maps a new-build `(new_line, new_col)` in this file back to the old build's coordinates.
    pub fn map_to_old(&self, new_line: u32, new_col: u32) -> RemappedPlace {
        if self.ambiguous {
            return RemappedPlace::Replaced;
        }
        // Check explicit line-level moved segments before hunks so structural moves win over
        // surrounding replacement hunks.
        for m in &self.moves {
            if m.new_line == new_line && new_col >= m.new_col_from && new_col <= m.new_col_to {
                let old_col = i64::from(new_col) - i64::from(m.col_delta);
                if let Ok(old_col) = u32::try_from(old_col)
                    && old_col >= 1
                {
                    return if (m.old_line, old_col) == (new_line, new_col) {
                        RemappedPlace::Unchanged
                    } else {
                        RemappedPlace::Moved(m.old_line, old_col)
                    };
                }
                return RemappedPlace::Replaced;
            }
        }
        if self.hunks.is_empty() {
            return RemappedPlace::Unchanged;
        }
        let pos = (new_line, new_col);
        let idx = self
            .hunks
            .partition_point(|h| (h.new_start_line, h.new_start_col) <= pos);
        if idx == 0 {
            return RemappedPlace::Unchanged;
        }
        let h = &self.hunks[idx - 1];
        if pos < (h.new_end_line, h.new_end_col) {
            return RemappedPlace::Replaced;
        }
        let (old_line, old_col) = if new_line == h.new_end_line {
            (
                h.old_end_line,
                h.old_end_col.saturating_add(new_col - h.new_end_col),
            )
        } else {
            (
                h.old_end_line.saturating_add(new_line - h.new_end_line),
                new_col,
            )
        };
        if (old_line, old_col) == pos {
            RemappedPlace::Unchanged
        } else {
            RemappedPlace::Moved(old_line, old_col)
        }
    }
}

impl NvEncode for FilePlaceRemap {
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        self.file.encode(w)?;
        self.hunks.encode(w)?;
        self.moves.encode(w)?;
        self.ambiguous.encode(w)
    }
}

impl NvDecode for FilePlaceRemap {
    const MIN_ENCODED_BYTES: usize = 13;

    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let file = String::decode(r)?;
        let hunks = Vec::<PlaceHunk>::decode(r)?;
        let moves = Vec::<PlaceMove>::decode(r)?;
        let ambiguous = bool::decode(r)?;
        Ok(Self {
            file,
            hunks,
            moves,
            ambiguous,
        })
    }
}

/// Outcome of mapping a new-build `(line, col)` back to the previous build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemappedPlace {
    /// Source location did not shift relative to the previous build.
    Unchanged,
    /// Source location shifted from `(old_line, old_col)` in the previous build.
    Moved(u32, u32),
    /// Source location lies inside newly inserted or replaced text (must not inherit an old slot).
    Replaced,
}

/// Per-file place remap table sent with Tier-2 rebuilds so `StateSlab` hydration preserves
/// callsite-keyed signals whose lines or columns shifted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaceRemap {
    /// Per-file edit hunks and moves for every file that changed between the old and new builds.
    pub files: Vec<FilePlaceRemap>,
}

impl NvEncode for PlaceRemap {
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        self.files.encode(w)
    }
}

impl NvDecode for PlaceRemap {
    const MIN_ENCODED_BYTES: usize = 4;

    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let files = Vec::<FilePlaceRemap>::decode(r)?;
        Ok(Self { files })
    }
}

impl PlaceRemap {
    /// Returns `true` when no file has recorded edit hunks, moved segments, or ambiguity flags.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.files
            .iter()
            .all(|f| !f.ambiguous && f.hunks.is_empty() && f.moves.is_empty())
    }

    /// Maps a new-build `(file, new_line, new_col)` back to the old build's coordinates.
    pub fn map_to_old(&self, file: &str, new_line: u32, new_col: u32) -> RemappedPlace {
        let Some(entry) = self.files.iter().find(|f| is_same_file(&f.file, file)) else {
            return RemappedPlace::Unchanged;
        };
        entry.map_to_old(new_line, new_col)
    }
}

/// Attaches encoded [`PlaceRemap`] bytes as a non-live metadata record inside an `NVSS` v2
/// `StateSlab` snapshot, recomputing the snapshot header and `XXH64` checksum.
///
/// Returns `None` if `snapshot` or `place_remap` is empty, or if `snapshot` is not a valid `NVSS`
/// v2 buffer (allowing callers to fall back to `snapshot` untouched for custom non-`NVSS` apps).
pub fn attach_place_remap(snapshot: &[u8], place_remap: &[u8]) -> Option<Vec<u8>> {
    if snapshot.len() < STATE_SNAPSHOT_HEADER_BYTES || place_remap.is_empty() {
        return None;
    }
    if snapshot[0..4] != STATE_SNAPSHOT_MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(snapshot[4..8].try_into().ok()?);
    if version != STATE_SNAPSHOT_VERSION {
        return None;
    }
    let slot_count = u32::from_le_bytes(snapshot[8..12].try_into().ok()?) as usize;
    let words_len = u32::from_le_bytes(snapshot[12..16].try_into().ok()?) as usize;
    let bytes_len = u32::from_le_bytes(snapshot[16..20].try_into().ok()?) as usize;

    let headers_bytes = slot_count.checked_mul(STATE_SLOT_HEADER_BYTES)?;
    let words_bytes = words_len.checked_mul(4)?;
    let expected_payload = headers_bytes
        .checked_add(words_bytes)?
        .checked_add(bytes_len)?;
    if snapshot.len() != STATE_SNAPSHOT_HEADER_BYTES.checked_add(expected_payload)? {
        return None;
    }

    let new_slot_count = u32::try_from(slot_count.checked_add(1)?).ok()?;
    let remap_offset = u32::try_from(bytes_len).ok()?;
    let remap_len = u32::try_from(place_remap.len()).ok()?;
    let new_bytes_len = u32::try_from(bytes_len.checked_add(place_remap.len())?).ok()?;

    let mut out = Vec::with_capacity(
        snapshot
            .len()
            .checked_add(STATE_SLOT_HEADER_BYTES)?
            .checked_add(place_remap.len())?,
    );
    out.resize(STATE_SNAPSHOT_HEADER_BYTES, 0);

    let headers_end = STATE_SNAPSHOT_HEADER_BYTES + headers_bytes;
    // Copy existing slot headers verbatim, then append the non-live place-remap metadata header.
    out.extend_from_slice(&snapshot[STATE_SNAPSHOT_HEADER_BYTES..headers_end]);
    out.extend_from_slice(&0u64.to_le_bytes()); // key
    out.extend_from_slice(&PLACE_REMAP_META_TAG.to_le_bytes()); // type_tag
    out.extend_from_slice(&remap_offset.to_le_bytes()); // offset in bytes pool
    out.extend_from_slice(&remap_len.to_le_bytes()); // len in bytes pool
    out.extend_from_slice(&SLOT_REMAP_META_FLAGS.to_le_bytes()); // flags (non-live, bytes)

    // Copy existing words + bytes verbatim, then append the encoded PlaceRemap bytes.
    out.extend_from_slice(&snapshot[headers_end..]);
    out.extend_from_slice(place_remap);

    let checksum = xxh64(&out[STATE_SNAPSHOT_HEADER_BYTES..], 0);
    out[0..4].copy_from_slice(&STATE_SNAPSHOT_MAGIC);
    out[4..8].copy_from_slice(&STATE_SNAPSHOT_VERSION.to_le_bytes());
    out[8..12].copy_from_slice(&new_slot_count.to_le_bytes());
    out[12..16].copy_from_slice(&(words_len as u32).to_le_bytes());
    out[16..20].copy_from_slice(&new_bytes_len.to_le_bytes());
    out[20..28].copy_from_slice(&checksum.to_le_bytes());
    Some(out)
}

/// The compiler names files with platform path separators; tools always use `/`.
#[must_use]
pub fn is_same_file(remapped: &str, compiled: &str) -> bool {
    let slash = |b: u8| if b == b'\\' { b'/' } else { b };
    remapped.len() == compiled.len() && remapped.bytes().map(slash).eq(compiled.bytes().map(slash))
}
