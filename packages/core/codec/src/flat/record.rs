//! Schema descriptors for flat `u32`-word *record* resources: one value read by field, unlike the
//! operation streams of [`crate::FlatOpStreamDesc`].
//!
//! ```text
//! [header]? [field_0] [field_1] ... ( [item_0] [item_1] ... | [byte_len] [zero_padded_utf8...] )?
//! ```
//!
//! - The optional [`FlatRecordHeader`] word holds the tag that selects a [`FlatRecordShape`], small
//!   enum fields, and reserved bits that must be `0`.
//! - A shape is an ordered list of fixed [`FlatRecordField`]s and at most one trailing part: a
//!   counted list of fixed-stride items or a zero-padded UTF-8 string.
//! - The list's length and (optionally) its position are themselves fixed fields, so a count's
//!   bounds are the [`FlatRange`] of its field.
//!
//! [`FlatRecordDesc::rules`] resolves a descriptor into the Rust reader's validation at compile time;
//! `nativeview-codegen` renders the same rules into the C++, Java, Dart, Swift and TypeScript readers.

use super::rules::Rule;
use crate::{FlatOpFieldType, FloatConstraint};

/// What a reader does with a value outside its [`FlatRange`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutOfRange {
    /// The record is malformed.
    Reject,
    /// The value reads as the nearest bound (`-0.0` stays `-0.0`).
    Clamp,
}

/// Inclusive value range of a `U32` or `F32` field. `f64` holds every `u32` and `f32` exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatRange {
    /// Smallest accepted value.
    pub min: f64,
    /// Largest accepted value.
    pub max: f64,
    /// What happens to values outside.
    pub outside: OutOfRange,
}

/// One field of a [`FlatRecordShape`] or [`FlatRecordList`] item: `words` consecutive words of `ty`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatRecordField {
    /// `snake_case` field name.
    pub name: &'static str,
    /// One-word wire type: `U32`, `ColorRgba` or `F32`.
    pub ty: FlatOpFieldType,
    /// Consecutive words of `ty` (`1`: a scalar; more: an array read by index).
    pub words: u32,
    /// Accepted value range, when narrower than `ty`.
    pub range: Option<FlatRange>,
    /// A `U32` that is `0` or `1` and reads as a boolean.
    pub flag: bool,
    /// List items only: the value never falls below the previous item's.
    pub non_decreasing: bool,
    /// Checked by every reader, but only Rust uses the value: host views leave it out.
    pub rust_only: bool,
}

impl FlatRecordField {
    const fn new(name: &'static str, ty: FlatOpFieldType) -> Self {
        Self { name, ty, words: 1, range: None, flag: false, non_decreasing: false, rust_only: false }
    }

    /// Any `u32`.
    pub const fn u32(name: &'static str) -> Self {
        Self::new(name, FlatOpFieldType::U32)
    }

    /// A `u32` in `min..=max` (an enum value, or the length of a list).
    pub const fn u32_in(name: &'static str, min: u32, max: u32) -> Self {
        Self::u32(name).within(min as f64, max as f64)
    }

    /// A boolean word: `0` or `1`.
    pub const fn flag(name: &'static str) -> Self {
        let mut f = Self::u32_in(name, 0, 1);
        f.flag = true;
        f
    }

    /// A packed `r | g << 8 | b << 16 | a << 24` color.
    pub const fn color(name: &'static str) -> Self {
        Self::new(name, FlatOpFieldType::ColorRgba)
    }

    /// An `f32` satisfying `constraint`.
    pub const fn f32(name: &'static str, constraint: FloatConstraint) -> Self {
        Self::new(name, FlatOpFieldType::F32(constraint))
    }

    /// `words` consecutive values.
    pub const fn array(mut self, words: u32) -> Self {
        self.words = words;
        self
    }

    /// Rejects values outside `min..=max`.
    pub const fn within(mut self, min: f64, max: f64) -> Self {
        self.range = Some(FlatRange { min, max, outside: OutOfRange::Reject });
        self
    }

    /// Reads values outside `min..=max` as the nearest bound.
    pub const fn clamped(mut self, min: f64, max: f64) -> Self {
        self.range = Some(FlatRange { min, max, outside: OutOfRange::Clamp });
        self
    }

    /// Rejects a list whose values ever fall from one item to the next.
    pub const fn non_decreasing(mut self) -> Self {
        self.non_decreasing = true;
        self
    }

    /// Leaves the field out of the host views.
    pub const fn rust_only(mut self) -> Self {
        self.rust_only = true;
        self
    }

    /// Whether `word` is an accepted value of this field.
    #[inline(always)]
    pub const fn accepts(&self, word: u32) -> bool {
        self.rule().accepts(word)
    }

    /// The accepted values, with the constraint and a rejecting range merged.
    #[inline(always)]
    pub(super) const fn rule(&self) -> Rule {
        let range = match self.range {
            Some(FlatRange { min, max, outside: OutOfRange::Reject }) => Some((min, max)),
            _ => None,
        };
        match (self.ty, range) {
            (FlatOpFieldType::F32(FloatConstraint::Finite), None) => Rule::Finite,
            (FlatOpFieldType::F32(constraint), _) => {
                let lo = match constraint {
                    FloatConstraint::Finite => f32::MIN,
                    FloatConstraint::NonNegative => 0.0,
                    FloatConstraint::Positive => f32::from_bits(1),
                };
                match range {
                    Some((min, max)) => Rule::Float { lo: lo.max(min as f32), hi: max as f32 },
                    None => Rule::Float { lo, hi: f32::MAX },
                }
            }
            (_, Some((min, max))) => Rule::Word { lo: min as u32, hi: max as u32 },
            (_, None) => Rule::Any,
        }
    }

    /// The value a reader reports for an accepted `f32`: itself, or the nearest bound of a
    /// [`OutOfRange::Clamp`] range.
    #[inline(always)]
    pub const fn read_f32(&self, word: u32) -> f32 {
        let v = f32::from_bits(word);
        match self.range {
            Some(FlatRange { min, max, outside: OutOfRange::Clamp }) => {
                if (v as f64) < min {
                    min as f32
                } else if (v as f64) > max {
                    max as f32
                } else {
                    v
                }
            }
            _ => v,
        }
    }

    /// The word a reader reports for an accepted `word` ([`Self::read_f32`] for floats).
    #[inline]
    pub const fn read_word(&self, word: u32) -> u32 {
        match self.ty {
            FlatOpFieldType::F32(_) => self.read_f32(word).to_bits(),
            _ => word,
        }
    }
}

/// Words of `fields` in sequence.
pub const fn flat_record_words(fields: &[FlatRecordField]) -> usize {
    let mut words = 0;
    let mut i = 0;
    while i < fields.len() {
        words += fields[i].words as usize;
        i += 1;
    }
    words
}

/// Trailing list of fixed-stride items; the record ends exactly after the last one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatRecordList {
    /// `snake_case` singular accessor (`"stop"`).
    pub name: &'static str,
    /// `PascalCase` item type (`"MaskStop"`).
    pub item: &'static str,
    /// Fixed `U32` field holding the item count; its range bounds the list.
    pub count: &'static str,
    /// Fixed `U32` field holding the first item's word index, when other data may precede the
    /// items (`None`: they follow the fixed fields).
    pub offset: Option<&'static str>,
    /// Fields of one item.
    pub fields: &'static [FlatRecordField],
}

/// Named content rule of a [`FlatRecordStr`], implemented once per language runtime next to its
/// UTF-8 validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlatStrPolicy {
    /// A URI or asset path that cannot run script or escape a CSS string
    /// ([`crate::resource_uri_allowed`]).
    ResourceUri,
}

impl FlatStrPolicy {
    /// `snake_case` name the language helpers derive theirs from.
    pub const fn name(self) -> &'static str {
        match self {
            Self::ResourceUri => "resource_uri",
        }
    }
}

/// Trailing `[byte_len, zero_padded_utf8_le_words...]` string; the record ends exactly after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlatRecordStr {
    /// `snake_case` field name.
    pub name: &'static str,
    /// Largest accepted UTF-8 byte length.
    pub max_bytes: u32,
    /// Content rule on top of strict UTF-8.
    pub policy: Option<FlatStrPolicy>,
}

/// Trailing table of counted `u32` sub-slices with monotonic end-word indices immediately after
/// the fixed fields (`end_words[0..count]`), followed by the concatenated sub-slice words.
///
/// For slice `i` (`0..count`): `start = (i == 0) ? (after + count) : end_words[i - 1]`,
/// `end = end_words[i]`, with `start < end <= words.len()`, `end - start <= max_slice_words`, and
/// `end_words[count - 1] == words.len()` (or `words.len() == after` when `count == 0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlatRecordWordSlices {
    /// `snake_case` singular accessor name (e.g. `"cutout_shape"`).
    pub name: &'static str,
    /// Fixed `U32` field holding the slice count; its range bounds the table.
    pub count: &'static str,
    /// Largest accepted word length of a single sub-slice (`>= 1`).
    pub max_slice_words: u32,
}

/// The variable-length part of a shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FlatRecordTail {
    /// Nothing follows the fixed fields.
    None,
    /// A counted list.
    List(FlatRecordList),
    /// A string.
    Str(FlatRecordStr),
    /// A counted table of word-aligned sub-slices with monotonic end-word indices.
    WordSlices(FlatRecordWordSlices),
}

/// One variant of a record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatRecordShape {
    /// `PascalCase` name (`"Linear"`).
    pub name: &'static str,
    /// Header tag selecting this shape (`0` for the only shape of a record without header).
    pub tag: u32,
    /// Fixed fields after the header.
    pub fields: &'static [FlatRecordField],
    /// Variable-length part.
    pub tail: FlatRecordTail,
}

/// A small enum packed into the header word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlatHeaderField {
    /// `snake_case` field name.
    pub name: &'static str,
    /// Lowest bit.
    pub shift: u32,
    /// Width in bits.
    pub bits: u32,
    /// Largest accepted value.
    pub max: u32,
}

/// First word of a tagged record: the tag in the low bits, then `fields`; every other bit is `0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlatRecordHeader {
    /// Width of the tag, which starts at bit `0`.
    pub tag_bits: u32,
    /// Enums packed above the tag.
    pub fields: &'static [FlatHeaderField],
}

/// `bits` low bits set.
pub(super) const fn low_bits(bits: u32) -> u32 {
    if bits >= 32 { u32::MAX } else { (1 << bits) - 1 }
}

impl FlatRecordHeader {
    /// The tag of header `word`.
    #[inline(always)]
    pub const fn tag(&self, word: u32) -> u32 {
        word & low_bits(self.tag_bits)
    }

    /// Bits no tag or field uses.
    pub const fn reserved_mask(&self) -> u32 {
        let mut used = low_bits(self.tag_bits);
        let mut i = 0;
        while i < self.fields.len() {
            used |= low_bits(self.fields[i].bits) << self.fields[i].shift;
            i += 1;
        }
        !used
    }
}

impl FlatHeaderField {
    /// This field's value in header `word`.
    #[inline(always)]
    pub const fn read(&self, word: u32) -> u32 {
        (word >> self.shift) & low_bits(self.bits)
    }
}

/// Complete descriptor of a flat record resource.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatRecordDesc {
    /// `PascalCase` name (`"MaskImage"` -> `MaskImageView` / `NvMaskImageView`).
    pub name: &'static str,
    /// Resource kind string hashed with XXH64 (`Key64::of(kind_name)`).
    pub kind_name: &'static str,
    /// Tagged first word; without it `shapes` holds exactly one shape.
    pub header: Option<FlatRecordHeader>,
    /// Every variant.
    pub shapes: &'static [FlatRecordShape],
    /// Whether the host runtimes also get an encoder (apps and test fixtures that write the
    /// resource). Only for a record that is its count followed by scalar items.
    pub host_encoder: bool,
}
