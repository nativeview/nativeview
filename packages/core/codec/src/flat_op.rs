//! Generic schema descriptors for flat 4-byte-aligned (`u32`-word) operation-stream resources.
//!
//! A flat word-op stream uses the little-endian wire layout:
//! ```text
//! [op_count: u32] [header_field_0] [header_field_1] ...
//!   for _ in 0..op_count:
//!     [opcode: u32] [field_0 ...] [field_1 ...] ...
//! ```
//! Each scalar field occupies one little-endian 32-bit word (`u32`, `ColorRgba` packed as
//! `r | (g << 8) | (b << 16) | (a << 24)`, or IEEE-754 `f32`). Variable-length
//! [`FlatOpFieldType::StrSlice`] fields encode `[byte_len: u32, zero_padded_utf8_le_words...]`
//! (`1 + byte_len.div_ceil(4)` words, strict UTF-8, trailing padding bytes zeroed, matching
//! `nativeview-store`'s `write_str_words`/`validate_str_words`). Variable-length
//! [`FlatOpFieldType::Point2Slice`] fields encode `[count: u32, (x: f32, y: f32) * count]` and
//! must appear as the final field of their operation. Optional fixed [`FlatOpStreamDesc::header`]
//! scalar fields (e.g. a picture `viewBox`) follow `op_count` and reach every generated sink once,
//! through `onHeader`, before the first operation.

/// Validation predicate enforced on decoded IEEE-754 `f32` words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatConstraint {
    /// Rejects `NaN`, `+Inf`, and `-Inf`.
    Finite,
    /// Rejects `NaN`, `+Inf`, `-Inf`, and strictly negative values (`< 0.0`).
    /// IEEE-754 `-0.0 >= 0.0` is `true` across Rust, C++, Java, Swift, Dart, and JS/TS.
    NonNegative,
    /// Rejects `NaN`, `+Inf`, `-Inf`, zero (either sign), and negative values (`<= 0.0`), e.g. a
    /// `viewBox` extent that a reader divides by.
    Positive,
}

impl FloatConstraint {
    /// Returns `true` when `value` satisfies this constraint.
    #[inline]
    pub const fn check(self, value: f32) -> bool {
        match self {
            Self::Finite => value.is_finite(),
            Self::NonNegative => value.is_finite() && value >= 0.0,
            Self::Positive => value.is_finite() && value > 0.0,
        }
    }
}

/// Cross-field zero-mask invariant conditioned on a [`FlatOpFlagBitDesc`] bit:
/// the referenced `U32` or `ColorRgba` scalar field in the same operation MUST satisfy
/// `(field_word & mask) == 0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlatOpZeroMask {
    /// `snake_case` name of a scalar `U32` or `ColorRgba` field in the same operation.
    pub field: &'static str,
    /// Non-zero bitmask that must be zero in `field` when the condition holds.
    pub mask: u32,
}

/// One named bit inside a [`FlatOpFieldType::BitFlags`] word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlatOpFlagBitDesc {
    /// `SCREAMING_SNAKE_CASE` constant name (e.g. `"PAINT_FILL"`).
    pub name: &'static str,
    /// Zero-based bit index (`0..32`; bit value is `1u32 << bit`).
    pub bit: u8,
    /// Bitmask of other bits in the same word that MUST be set whenever this bit is set
    /// (`0` when unconstrained).
    pub requires: u32,
    /// Optional zero-mask check enforced on a sibling scalar field when this bit is CLEAR.
    pub zero_when_clear: Option<FlatOpZeroMask>,
    /// Optional zero-mask check enforced on a sibling scalar field when this bit is SET.
    pub zero_when_set: Option<FlatOpZeroMask>,
}

impl FlatOpFlagBitDesc {
    /// Declares an unconstrained flag bit at `1u32 << bit`.
    #[inline]
    pub const fn new(name: &'static str, bit: u8) -> Self {
        Self {
            name,
            bit,
            requires: 0,
            zero_when_clear: None,
            zero_when_set: None,
        }
    }

    /// Requires every bit in `mask` to be set whenever this bit is set.
    #[inline]
    pub const fn requires(mut self, mask: u32) -> Self {
        self.requires = mask;
        self
    }

    /// Enforces `(field & mask) == 0` whenever this bit is CLEAR.
    #[inline]
    pub const fn zero_when_clear(mut self, field: &'static str, mask: u32) -> Self {
        self.zero_when_clear = Some(FlatOpZeroMask { field, mask });
        self
    }

    /// Enforces `(field & mask) == 0` whenever this bit is SET.
    #[inline]
    pub const fn zero_when_set(mut self, field: &'static str, mask: u32) -> Self {
        self.zero_when_set = Some(FlatOpZeroMask { field, mask });
        self
    }

    /// Bitmask `1u32 << self.bit`.
    #[inline]
    pub const fn mask(self) -> u32 {
        1u32 << self.bit
    }
}

/// Union mask of every declared bit in `bits`.
#[inline]
pub const fn flat_op_bit_flags_mask(bits: &[FlatOpFlagBitDesc]) -> u32 {
    let mut mask = 0u32;
    let mut i = 0;
    while i < bits.len() {
        mask |= 1u32 << bits[i].bit;
        i += 1;
    }
    mask
}

/// Validates a `BitFlags` word against unknown bits and every declared `requires` mask.
#[inline]
pub const fn validate_flat_op_bit_flags(bits: &[FlatOpFlagBitDesc], flags: u32) -> bool {
    let allowed = flat_op_bit_flags_mask(bits);
    if (flags & allowed) != flags {
        return false;
    }
    let mut i = 0;
    while i < bits.len() {
        let b = bits[i];
        let m = 1u32 << b.bit;
        if b.requires != 0 && (flags & m) != 0 && (flags & b.requires) != b.requires {
            return false;
        }
        i += 1;
    }
    true
}

/// Wire type and validation constraint for one field inside a [`FlatOpDesc`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlatOpFieldType {
    /// Single little-endian `u32` word.
    U32,
    /// Single little-endian `u32` bitflag word. Validators reject unknown bits outside the union
    /// of `bits`, enforce every bit's `requires` mask, and enforce any `zero_when_clear` /
    /// `zero_when_set` cross-field zero-mask checks.
    BitFlags {
        /// Optional `SCREAMING_SNAKE_CASE` constant name for the union of all declared bits
        /// (e.g. `Some("ALL_PAINT_FLAGS")`).
        all_const_name: Option<&'static str>,
        /// Named flag bits emitted as stream constants across every target language.
        bits: &'static [FlatOpFlagBitDesc],
    },
    /// Single little-endian `u32` RGBA8888 word (`r | (g << 8) | (b << 16) | (a << 24)`).
    ColorRgba,
    /// Single IEEE-754 little-endian `f32` word subject to [`FloatConstraint`].
    F32(FloatConstraint),
    /// Variable-length `(x, y)` `f32` vertex slice: `[count: u32, (x: f32, y: f32) * count]`.
    Point2Slice {
        /// Strict upper bound on vertex count per operation.
        max_len: u32,
        /// Constant identifier emitted in generated host decoders (e.g. `"MAX_POLYLINE_POINTS"`).
        max_const_name: &'static str,
        /// Float constraint applied to every decoded `(x, y)` coordinate.
        coord_constraint: FloatConstraint,
    },
    /// Variable-length word-padded UTF-8 string slice:
    /// `[byte_len: u32, zero_padded_utf8_le_words...]` (`1 + byte_len.div_ceil(4)` words).
    ///
    /// Matches `nativeview-store`'s `write_str_words` / `validate_str_words` wire layout: strict UTF-8,
    /// `byte_len <= max_bytes`, and trailing padding bytes in the final word MUST be zero.
    StrSlice {
        /// Strict upper bound on encoded UTF-8 byte length.
        max_bytes: u32,
    },
}

/// Named payload field inside a [`FlatOpDesc`], ordered in exact wire sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlatOpFieldDesc {
    /// `snake_case` field name (e.g. `"x0"`, `"radius"`, `"color"`, `"points"`).
    pub name: &'static str,
    /// Wire type and validation constraint.
    pub ty: FlatOpFieldType,
}

/// Single operation variant inside a [`FlatOpStreamDesc`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlatOpDesc {
    /// `PascalCase` operation name (e.g. `"FillRoundedRect"`, `"StrokePolyline"`).
    pub name: &'static str,
    /// Stable little-endian `u32` opcode word (`>= 1`).
    pub opcode: u32,
    /// Ordered payload fields immediately following the opcode word.
    pub fields: &'static [FlatOpFieldDesc],
}

impl FlatOpDesc {
    /// Number of fixed `u32` payload words preceding any trailing [`FlatOpFieldType::Point2Slice`]
    /// vertices (including the slice's `u32` vertex count word itself), or `None` when this
    /// operation contains variable-width [`FlatOpFieldType::StrSlice`] fields.
    #[inline]
    pub const fn fixed_words(&self) -> Option<usize> {
        if self.has_str_slice() {
            None
        } else {
            Some(self.fields.len())
        }
    }

    /// Minimum number of `u32` payload words for this operation (one word per scalar, slice count,
    /// or string byte-length prefix, excluding variable-length payload words).
    #[inline]
    pub const fn min_words(&self) -> usize {
        self.fields.len()
    }

    /// Returns `true` if this operation ends with a variable-length [`FlatOpFieldType::Point2Slice`].
    #[inline]
    pub const fn has_point_slice(&self) -> bool {
        if self.fields.is_empty() {
            return false;
        }
        matches!(
            self.fields[self.fields.len() - 1].ty,
            FlatOpFieldType::Point2Slice { .. }
        )
    }

    /// Returns `true` if this operation contains any [`FlatOpFieldType::StrSlice`] field.
    #[inline]
    pub const fn has_str_slice(&self) -> bool {
        let mut i = 0;
        while i < self.fields.len() {
            if matches!(self.fields[i].ty, FlatOpFieldType::StrSlice { .. }) {
                return true;
            }
            i += 1;
        }
        false
    }
}

/// Optional balanced push/pop scope discipline enforced by generated stream decoders
/// (e.g. `ClipRect` / `RestoreClip` capped at `MAX_CLIP_DEPTH = 64`).
///
/// Every generated decoder enforces identical semantics:
/// - Pushing while `depth < max_depth` increments `depth` BEFORE invoking the push callback
///   (so throwing callbacks still unwind cleanly).
/// - Pushing while `depth >= max_depth` skips the push callback and increments `overflow`.
/// - Popping while `overflow > 0` decrements `overflow` without invoking the pop callback.
/// - Popping while `overflow == 0 && depth > 0` decrements `depth` and invokes the pop callback.
/// - Popping while `overflow == 0 && depth == 0` is a no-op.
/// - On normal stream end or callback error/exception unwind, all remaining `depth` scopes are
///   closed by invoking the pop callback `depth` times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlatOpScopeDesc {
    /// Constant identifier for the depth cap (e.g. `"MAX_CLIP_DEPTH"`).
    pub limit_name: &'static str,
    /// Opcode that pushes a scope (e.g. `7` for `ClipRect`).
    pub push_opcode: u32,
    /// Opcode that pops a scope (e.g. `8` for `RestoreClip`; must have zero fields).
    pub pop_opcode: u32,
    /// Maximum live scope depth passed to the sink (e.g. `64`).
    pub max_depth: u32,
}

/// Complete schema descriptor for one flat 4-byte-aligned word-op stream resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlatOpStreamDesc {
    /// `PascalCase` stream name (e.g. `"DrawList"` -> `NvDrawList` / `nv_draw_list`).
    pub name: &'static str,
    /// Canonical resource kind string hashed via XXH64 (`Key64::of(kind_name)`).
    pub kind_name: &'static str,
    /// Constant identifier for the op-count upper bound (e.g. `"MAX_DRAW_OPS"`).
    pub max_ops_const_name: &'static str,
    /// Strict upper bound on operations per stream.
    pub max_ops: u32,
    /// Fixed scalar fields (no [`FlatOpFieldType::Point2Slice`]) following `op_count`, delivered to
    /// sinks once before the first operation (empty for plain op streams).
    pub header: &'static [FlatOpFieldDesc],
    /// Optional balanced push/pop scope pair.
    pub scope: Option<FlatOpScopeDesc>,
    /// All valid operation variants in canonical wire order.
    pub ops: &'static [FlatOpDesc],
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_OP: FlatOpDesc = FlatOpDesc {
        name: "StrokePolyline",
        opcode: 6,
        fields: &[
            FlatOpFieldDesc {
                name: "width",
                ty: FlatOpFieldType::F32(FloatConstraint::NonNegative),
            },
            FlatOpFieldDesc {
                name: "color",
                ty: FlatOpFieldType::ColorRgba,
            },
            FlatOpFieldDesc {
                name: "points",
                ty: FlatOpFieldType::Point2Slice {
                    max_len: 16_384,
                    max_const_name: "MAX_POLYLINE_POINTS",
                    coord_constraint: FloatConstraint::Finite,
                },
            },
        ],
    };

    #[test]
    fn float_constraints_handle_edge_values() {
        assert!(FloatConstraint::Finite.check(0.0));
        assert!(FloatConstraint::Finite.check(-0.0));
        assert!(FloatConstraint::Finite.check(-42.5));
        assert!(!FloatConstraint::Finite.check(f32::NAN));
        assert!(!FloatConstraint::Finite.check(f32::INFINITY));
        assert!(!FloatConstraint::Finite.check(f32::NEG_INFINITY));

        assert!(FloatConstraint::NonNegative.check(0.0));
        assert!(FloatConstraint::NonNegative.check(-0.0));
        assert!(FloatConstraint::NonNegative.check(1.25));
        assert!(!FloatConstraint::NonNegative.check(-0.0001));
        assert!(!FloatConstraint::NonNegative.check(f32::NAN));
        assert!(!FloatConstraint::NonNegative.check(f32::INFINITY));
        assert!(!FloatConstraint::NonNegative.check(f32::NEG_INFINITY));

        assert!(FloatConstraint::Positive.check(f32::MIN_POSITIVE));
        assert!(FloatConstraint::Positive.check(f32::from_bits(1)));
        assert!(FloatConstraint::Positive.check(f32::MAX));
        assert!(!FloatConstraint::Positive.check(0.0));
        assert!(!FloatConstraint::Positive.check(-0.0));
        assert!(!FloatConstraint::Positive.check(-1.0));
        assert!(!FloatConstraint::Positive.check(f32::NAN));
        assert!(!FloatConstraint::Positive.check(f32::INFINITY));
    }

    #[test]
    fn flat_op_desc_reports_word_shape() {
        assert_eq!(SAMPLE_OP.fixed_words(), Some(3));
        assert_eq!(SAMPLE_OP.min_words(), 3);
        assert!(SAMPLE_OP.has_point_slice());
        assert!(!SAMPLE_OP.has_str_slice());

        const TEXT_OP: FlatOpDesc = FlatOpDesc {
            name: "DrawText",
            opcode: 9,
            fields: &[
                FlatOpFieldDesc {
                    name: "x",
                    ty: FlatOpFieldType::F32(FloatConstraint::Finite),
                },
                FlatOpFieldDesc {
                    name: "text",
                    ty: FlatOpFieldType::StrSlice { max_bytes: 4096 },
                },
            ],
        };
        assert_eq!(TEXT_OP.fixed_words(), None);
        assert_eq!(TEXT_OP.min_words(), 2);
        assert!(!TEXT_OP.has_point_slice());
        assert!(TEXT_OP.has_str_slice());

        const EMPTY_OP: FlatOpDesc = FlatOpDesc {
            name: "RestoreClip",
            opcode: 8,
            fields: &[],
        };
        assert_eq!(EMPTY_OP.fixed_words(), Some(0));
        assert_eq!(EMPTY_OP.min_words(), 0);
        assert!(!EMPTY_OP.has_point_slice());
        assert!(!EMPTY_OP.has_str_slice());
    }

    #[test]
    fn bit_flags_helpers_enforce_unknown_and_requires() {
        const A: u32 = 1 << 0;
        const B: u32 = 1 << 1;
        const A_MOD: u32 = 1 << 2;
        const BITS: &[FlatOpFlagBitDesc] = &[
            FlatOpFlagBitDesc::new("FLAG_A", 0).zero_when_clear("a", 0xFFFF_FFFF),
            FlatOpFlagBitDesc::new("FLAG_B", 1),
            FlatOpFlagBitDesc::new("FLAG_A_MOD", 2)
                .requires(A)
                .zero_when_set("a", 0x00FF_FFFF),
        ];
        assert_eq!(flat_op_bit_flags_mask(BITS), A | B | A_MOD);
        assert!(validate_flat_op_bit_flags(BITS, 0));
        assert!(validate_flat_op_bit_flags(BITS, A));
        assert!(validate_flat_op_bit_flags(BITS, A | A_MOD | B));
        assert!(!validate_flat_op_bit_flags(BITS, A_MOD), "missing required A");
        assert!(!validate_flat_op_bit_flags(BITS, A | (1 << 3)), "unknown bit");
    }
}
