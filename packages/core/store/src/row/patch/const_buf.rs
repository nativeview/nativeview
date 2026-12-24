//! Compile-time (`const fn`) [`RowPatch`](super::RowPatch) word-slice builder ([`ConstPatchBuf`])
//! and table-header encoder.
//!
//! Enables proc-macros (`tw!`, `recipe!`) and static presets to emit validated `&'static [u32]`
//! [`RowPatchView`](super::RowPatchView) slices directly into `.rodata` by reading `NvTable`
//! `const` property descriptors (`TableDesc::key`, `Prop::{word, shift, mask, val_word, explicit_bit}`)
//! at compile time — zero runtime `OnceLock`, zero heap allocation, and zero duplicated table layout
//! offsets.

use nativeview_abi::table::{TableKey, Word, MAX_TABLE_WORDS};

use crate::tokens::SemanticColorSlot;

use super::{WordMask, WORD_OP_RESOURCE, WORD_OP_SCALAR, WORD_OP_SEMANTIC_COLOR};

/// Maximum distinct tables that can be staged in one [`ConstPatchBuf`].
pub const MAX_CONST_PATCH_TABLES: usize = 12;

const OP_UNSET: u8 = 0;
const OP_SCALAR: u8 = 1;
const OP_RESOURCE: u8 = 2;
const OP_SEMANTIC_COLOR: u8 = 3;

/// Encodes a [`RowPatch`](super::RowPatch) table section header `[key_lo, key_hi, op_count]`.
#[inline(always)]
pub const fn encode_table_header(key: TableKey, op_count: u32) -> [u32; 3] {
    [key.lo(), key.hi(), op_count]
}

#[derive(Debug, Clone, Copy)]
struct ConstTableEntry {
    key: u64,
    kinds: [u8; MAX_TABLE_WORDS],
    clear_masks: [u32; MAX_TABLE_WORDS],
    set_bits: [u32; MAX_TABLE_WORDS],
}

impl ConstTableEntry {
    const EMPTY: Self = Self {
        key: 0,
        kinds: [OP_UNSET; MAX_TABLE_WORDS],
        clear_masks: [0; MAX_TABLE_WORDS],
        set_bits: [0; MAX_TABLE_WORDS],
    };

    const fn op_count(&self) -> usize {
        let mut count = 0usize;
        let mut w = 0usize;
        while w < MAX_TABLE_WORDS {
            if self.kinds[w] != OP_UNSET {
                count += 1;
            }
            w += 1;
        }
        count
    }
}

/// Compile-time (`const fn`) builder for canonical flat `[u32]` [`RowPatch`](super::RowPatch)
/// buffers (strictly ascending `TableKey` and `word_idx`, automatic packed-bitfield coalescing,
/// and automatic inherited word-0 explicit-bit tracking).
#[derive(Debug, Clone, Copy)]
pub struct ConstPatchBuf {
    tables: [ConstTableEntry; MAX_CONST_PATCH_TABLES],
    table_count: usize,
}

impl ConstPatchBuf {
    /// Creates an empty [`ConstPatchBuf`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            tables: [ConstTableEntry::EMPTY; MAX_CONST_PATCH_TABLES],
            table_count: 0,
        }
    }

    /// Returns `true` when no operations have been staged.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.table_count == 0
    }

    /// Returns the number of distinct tables currently staged.
    #[inline]
    pub const fn table_count(&self) -> usize {
        self.table_count
    }

    const fn find_or_insert_table(&mut self, key: TableKey) -> usize {
        let k = key.0;
        let mut i = 0usize;
        while i < self.table_count {
            if self.tables[i].key == k {
                return i;
            }
            if self.tables[i].key > k {
                break;
            }
            i += 1;
        }
        assert!(
            self.table_count < MAX_CONST_PATCH_TABLES,
            "ConstPatchBuf exceeded MAX_CONST_PATCH_TABLES"
        );
        let mut j = self.table_count;
        while j > i {
            self.tables[j] = self.tables[j - 1];
            j -= 1;
        }
        self.tables[i] = ConstTableEntry::EMPTY;
        self.tables[i].key = k;
        self.table_count += 1;
        i
    }

    const fn push_raw(
        &mut self,
        key: TableKey,
        word: u8,
        kind: u8,
        clear_mask: u32,
        set_bits: Word,
    ) {
        let wi = word as usize;
        assert!(wi < MAX_TABLE_WORDS, "ConstPatchBuf word index out of range");
        assert!(clear_mask != 0, "ConstPatchBuf clear_mask must be non-zero");
        assert!(
            (set_bits & !clear_mask) == 0,
            "ConstPatchBuf set_bits outside clear_mask"
        );
        let ti = self.find_or_insert_table(key);
        let existing_kind = self.tables[ti].kinds[wi];
        if existing_kind == OP_UNSET {
            self.tables[ti].kinds[wi] = kind;
            self.tables[ti].clear_masks[wi] = clear_mask;
            self.tables[ti].set_bits[wi] = set_bits;
        } else {
            assert!(
                existing_kind == kind || clear_mask == u32::MAX,
                "ConstPatchBuf: conflicting op kinds on partial word update"
            );
            self.tables[ti].kinds[wi] = kind;
            self.tables[ti].clear_masks[wi] |= clear_mask;
            self.tables[ti].set_bits[wi] =
                WordMask(clear_mask).apply(self.tables[ti].set_bits[wi], set_bits);
        }
    }

    /// Stages a scalar/bitfield word update using raw property metadata, setting word-0's explicit
    /// bit automatically when `explicit_bit < 32`.
    #[inline]
    pub const fn set_scalar_raw(
        mut self,
        key: TableKey,
        word: u8,
        shift: u8,
        mask: u32,
        val_bits: u32,
        explicit_bit: u8,
    ) -> Self {
        let shifted = (val_bits << (shift as u32)) & mask;
        self.push_raw(key, word, OP_SCALAR, mask, shifted);
        if explicit_bit < 32 {
            let bit = 1u32 << (explicit_bit as u32);
            self.push_raw(key, 0, OP_SCALAR, bit, bit);
        }
        self
    }

    /// Stages a wide optional (`Option<f32 | i32 | u32 | Rgba>`) property update consisting of a
    /// 1-bit presence flag at `(word, shift, mask)` and a 32-bit payload word at `val_word`.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub const fn set_wide_opt_raw(
        mut self,
        key: TableKey,
        word: u8,
        shift: u8,
        mask: u32,
        val_word: u8,
        present: bool,
        val_bits: u32,
        explicit_bit: u8,
    ) -> Self {
        let presence_bit = if present { 1u32 } else { 0u32 };
        let shifted = (presence_bit << (shift as u32)) & mask;
        self.push_raw(key, word, OP_SCALAR, mask, shifted);
        self.push_raw(key, val_word, OP_SCALAR, u32::MAX, if present { val_bits } else { 0 });
        if explicit_bit < 32 {
            let bit = 1u32 << (explicit_bit as u32);
            self.push_raw(key, 0, OP_SCALAR, bit, bit);
        }
        self
    }

    /// Stages a live [`SemanticColorSlot`] (`WordOpKind::SemanticColor`) word update for a full
    /// 32-bit `Rgba` property, setting word-0's explicit bit automatically when `explicit_bit < 32`.
    #[inline]
    pub const fn set_semantic_color_raw(
        mut self,
        key: TableKey,
        word: u8,
        slot: SemanticColorSlot,
        explicit_bit: u8,
    ) -> Self {
        if !slot.is_some() {
            return self;
        }
        self.push_raw(
            key,
            word,
            OP_SEMANTIC_COLOR,
            u32::MAX,
            slot.raw() as u32,
        );
        if explicit_bit < 32 {
            let bit = 1u32 << (explicit_bit as u32);
            self.push_raw(key, 0, OP_SCALAR, bit, bit);
        }
        self
    }

    /// Stages a `ResourceId::NONE` (`0`) clear op (`WordOpKind::Resource`) for a `Res<R>` field
    /// (e.g. `shadow-none` clearing `Visual::BOX_SHADOWS` with zero heap interning).
    #[inline]
    pub const fn set_resource_none_raw(
        mut self,
        key: TableKey,
        word: u8,
        explicit_bit: u8,
    ) -> Self {
        self.push_raw(key, word, OP_RESOURCE, u32::MAX, 0);
        if explicit_bit < 32 {
            let bit = 1u32 << (explicit_bit as u32);
            self.push_raw(key, 0, OP_SCALAR, bit, bit);
        }
        self
    }

    /// Computes the exact flat `u32` word count required to encode this patch via [`Self::write_into`].
    #[inline]
    pub const fn word_len(&self) -> usize {
        let mut len = 1usize;
        let mut t = 0usize;
        while t < self.table_count {
            let ops = self.tables[t].op_count();
            if ops > 0 {
                len += 3 + ops * 3;
            }
            t += 1;
        }
        len
    }

    /// Encodes this patch into an exact-sized canonical flat `[u32; N]` array suitable for
    /// [`crate::RowPatchView::from_validated_words`].
    pub const fn write_into<const N: usize>(&self) -> [u32; N] {
        assert!(N == self.word_len(), "ConstPatchBuf::write_into buffer length mismatch");
        let mut out = [0u32; N];
        let mut non_empty_tables = 0u32;
        let mut t = 0usize;
        while t < self.table_count {
            if self.tables[t].op_count() > 0 {
                non_empty_tables += 1;
            }
            t += 1;
        }
        out[0] = non_empty_tables;
        let mut pos = 1usize;
        let mut t = 0usize;
        while t < self.table_count {
            let entry = &self.tables[t];
            let ops = entry.op_count();
            if ops > 0 {
                let hdr = encode_table_header(nativeview_abi::Key64(entry.key), ops as u32);
                out[pos] = hdr[0];
                out[pos + 1] = hdr[1];
                out[pos + 2] = hdr[2];
                pos += 3;
                let mut w = 0usize;
                while w < MAX_TABLE_WORDS {
                    let kind = entry.kinds[w];
                    if kind != OP_UNSET {
                        let tag = match kind {
                            OP_SCALAR => WORD_OP_SCALAR,
                            OP_RESOURCE => WORD_OP_RESOURCE,
                            OP_SEMANTIC_COLOR => WORD_OP_SEMANTIC_COLOR,
                            _ => WORD_OP_SCALAR,
                        };
                        out[pos] = (w as u32) | ((tag as u32) << 16);
                        out[pos + 1] = entry.clear_masks[w];
                        out[pos + 2] = entry.set_bits[w];
                        pos += 3;
                    }
                    w += 1;
                }
            }
            t += 1;
        }
        assert!(pos == N, "ConstPatchBuf::write_into short write");
        out
    }
}

impl Default for ConstPatchBuf {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}
