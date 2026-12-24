//! `TableField`, `ScalarField`, and typed property handles (`Prop`, `StrProp`, `ResProp`).

use core::marker::PhantomData;

use nativeview_abi::table::{FieldKind, OptEncoding, PackKind, ValueSetDesc, Word, NO_VAL_WORD};

use crate::resource::FlatResource;
use crate::row::{RowRef, RowWriter};
use crate::table::NvTable;
use crate::value::{Rgba, WordValue};

/// Marker field type: a UTF-8 string stored as two words `{ offset, len }` in the text arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Str;

/// Marker field type: a `ResourceId` word referencing a deduplicated flat-word blob of type `R`.
pub struct Res<R: FlatResource>(PhantomData<fn() -> R>);

/// Field type metadata consumed by `#[derive(NvTable)]` and compile-time `pack_table`.
pub trait TableField {
    /// Reflection field kind emitted into `TableDesc`.
    const KIND: FieldKind;
    /// Optionality & bit-encoding discriminator hashed into `TableDesc::schema_hash`.
    const OPT_ENCODING: OptEncoding;
    /// Bits occupied in its primary word (`1..=32` for scalar, `1` for wide `Option<T>`, `64` for 64-bit/`Str`).
    const BITS: u8;
    /// Word packing layout shape (`Scalar`, `WideOpt`, `Wide64`, `Str`, `Resource`).
    const PACK_KIND: PackKind;
    /// Named values the field holds (see [`WordValue::VALUES`]).
    const VALUES: Option<&'static ValueSetDesc> = None;
}

/// Uniform read/write/patch codec for scalar, narrow `Option<T: OptWord>`, wide
/// `Option<f32|u32|i32|Rgba>`, and 64-bit (`u64`/`i64`/`f64`) table fields.
pub trait ScalarField: TableField + Copy {
    /// Reads and decodes this field directly from a raw table word slice `row`.
    fn read_row(row: &[Word], word: usize, shift: u32, mask: u32, val_word: usize) -> Self;
    /// Encodes and writes `self` into `writer`, updating dirty masks and node effects.
    fn write_row(
        self,
        writer: &mut RowWriter<'_>,
        word: usize,
        shift: u32,
        mask: u32,
        val_word: usize,
    );
    /// Emits `(word_idx, clear_mask, set_bits)` masked patch operations for [`crate::RowPatch`].
    fn encode_patch_ops(
        self,
        word: usize,
        shift: u32,
        mask: u32,
        val_word: usize,
        emit: &mut dyn FnMut(usize, u32, u32),
    );

    /// Convenience wrapper that reads this field from a sealed [`RowRef`].
    #[inline(always)]
    fn read_ref(row: RowRef<'_>, word: usize, shift: u32, mask: u32, val_word: usize) -> Self {
        Self::read_row(row.words(), word, shift, mask, val_word)
    }
}

impl<T: WordValue> TableField for T {
    const KIND: FieldKind = T::KIND;
    const OPT_ENCODING: OptEncoding = T::OPT_ENCODING;
    const BITS: u8 = T::BITS;
    const PACK_KIND: PackKind = PackKind::Scalar;
    const VALUES: Option<&'static ValueSetDesc> = T::VALUES;
}

impl<T: WordValue> ScalarField for T {
    #[inline(always)]
    fn read_row(row: &[Word], word: usize, shift: u32, mask: u32, _val_word: usize) -> Self {
        T::from_masked_bits((row[word] & mask) >> shift, mask.count_ones())
    }

    #[inline(always)]
    fn write_row(
        self,
        writer: &mut RowWriter<'_>,
        word: usize,
        shift: u32,
        mask: u32,
        _val_word: usize,
    ) {
        writer.put(word, shift, mask, self.to_masked_bits(mask.count_ones()));
    }

    #[inline(always)]
    fn encode_patch_ops(
        self,
        word: usize,
        shift: u32,
        mask: u32,
        _val_word: usize,
        emit: &mut dyn FnMut(usize, u32, u32),
    ) {
        let bits = self.to_masked_bits(mask.count_ones());
        emit(word, mask, (bits << shift) & mask);
    }
}

macro_rules! impl_wide_opt_field {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl TableField for Option<$ty> {
                const KIND: FieldKind = <$ty as WordValue>::KIND;
                const OPT_ENCODING: OptEncoding = OptEncoding::WideBit;
                const BITS: u8 = 1;
                const PACK_KIND: PackKind = PackKind::WideOpt;
                const VALUES: Option<&'static ValueSetDesc> = <$ty as WordValue>::VALUES;
            }

            impl ScalarField for Option<$ty> {
                #[inline(always)]
                fn read_row(
                    row: &[Word],
                    word: usize,
                    shift: u32,
                    _mask: u32,
                    val_word: usize,
                ) -> Self {
                    if (row[word] >> shift) & 1 != 0 {
                        Some(<$ty as WordValue>::from_bits(row[val_word]))
                    } else {
                        None
                    }
                }

                #[inline(always)]
                fn write_row(
                    self,
                    writer: &mut RowWriter<'_>,
                    word: usize,
                    shift: u32,
                    mask: u32,
                    val_word: usize,
                ) {
                    let (present, bits) = match self {
                        Some(v) => (1u32, <$ty as WordValue>::to_bits(v)),
                        None => (0u32, 0u32),
                    };
                    writer.put(word, shift, mask, present);
                    writer.put(val_word, 0, u32::MAX, bits);
                }

                #[inline(always)]
                fn encode_patch_ops(
                    self,
                    word: usize,
                    shift: u32,
                    mask: u32,
                    val_word: usize,
                    emit: &mut dyn FnMut(usize, u32, u32),
                ) {
                    let (present, bits) = match self {
                        Some(v) => (1u32, <$ty as WordValue>::to_bits(v)),
                        None => (0u32, 0u32),
                    };
                    emit(word, mask, (present << shift) & mask);
                    emit(val_word, u32::MAX, bits);
                }
            }
        )+
    };
}

impl_wide_opt_field!(f32, u32, i32, Rgba);

impl TableField for u64 {
    const KIND: FieldKind = FieldKind::U64;
    const OPT_ENCODING: OptEncoding = OptEncoding::Required;
    const BITS: u8 = 64;
    const PACK_KIND: PackKind = PackKind::Wide64;
}

impl ScalarField for u64 {
    #[inline(always)]
    fn read_row(row: &[Word], word: usize, _shift: u32, _mask: u32, _val_word: usize) -> Self {
        (row[word] as u64) | ((row[word + 1] as u64) << 32)
    }
    #[inline(always)]
    fn write_row(
        self,
        writer: &mut RowWriter<'_>,
        word: usize,
        _shift: u32,
        _mask: u32,
        _val_word: usize,
    ) {
        writer.put(word, 0, u32::MAX, self as u32);
        writer.put(word + 1, 0, u32::MAX, (self >> 32) as u32);
    }
    #[inline(always)]
    fn encode_patch_ops(
        self,
        word: usize,
        _shift: u32,
        _mask: u32,
        _val_word: usize,
        emit: &mut dyn FnMut(usize, u32, u32),
    ) {
        emit(word, u32::MAX, self as u32);
        emit(word + 1, u32::MAX, (self >> 32) as u32);
    }
}

impl TableField for i64 {
    const KIND: FieldKind = FieldKind::I64;
    const OPT_ENCODING: OptEncoding = OptEncoding::Required;
    const BITS: u8 = 64;
    const PACK_KIND: PackKind = PackKind::Wide64;
}

impl ScalarField for i64 {
    #[inline(always)]
    fn read_row(row: &[Word], word: usize, shift: u32, mask: u32, val_word: usize) -> Self {
        u64::read_row(row, word, shift, mask, val_word) as i64
    }
    #[inline(always)]
    fn write_row(
        self,
        writer: &mut RowWriter<'_>,
        word: usize,
        shift: u32,
        mask: u32,
        val_word: usize,
    ) {
        (self as u64).write_row(writer, word, shift, mask, val_word);
    }
    #[inline(always)]
    fn encode_patch_ops(
        self,
        word: usize,
        shift: u32,
        mask: u32,
        val_word: usize,
        emit: &mut dyn FnMut(usize, u32, u32),
    ) {
        (self as u64).encode_patch_ops(word, shift, mask, val_word, emit);
    }
}

impl TableField for f64 {
    const KIND: FieldKind = FieldKind::F64;
    const OPT_ENCODING: OptEncoding = OptEncoding::Required;
    const BITS: u8 = 64;
    const PACK_KIND: PackKind = PackKind::Wide64;
}

impl ScalarField for f64 {
    #[inline(always)]
    fn read_row(row: &[Word], word: usize, shift: u32, mask: u32, val_word: usize) -> Self {
        f64::from_bits(u64::read_row(row, word, shift, mask, val_word))
    }
    #[inline(always)]
    fn write_row(
        self,
        writer: &mut RowWriter<'_>,
        word: usize,
        shift: u32,
        mask: u32,
        val_word: usize,
    ) {
        self.to_bits().write_row(writer, word, shift, mask, val_word);
    }
    #[inline(always)]
    fn encode_patch_ops(
        self,
        word: usize,
        shift: u32,
        mask: u32,
        val_word: usize,
        emit: &mut dyn FnMut(usize, u32, u32),
    ) {
        self.to_bits().encode_patch_ops(word, shift, mask, val_word, emit);
    }
}

impl TableField for Str {
    const KIND: FieldKind = FieldKind::Str;
    const OPT_ENCODING: OptEncoding = OptEncoding::Required;
    const BITS: u8 = 64;
    const PACK_KIND: PackKind = PackKind::Str;
}

impl<R: FlatResource> TableField for Res<R> {
    const KIND: FieldKind = FieldKind::Resource;
    const OPT_ENCODING: OptEncoding = OptEncoding::Required;
    const BITS: u8 = 32;
    const PACK_KIND: PackKind = PackKind::Resource;
}

/// Typed handle to a packed scalar or wide-optional field: `tx.set(node, Visual::OPACITY, 0.5)`.
pub struct Prop<T, V> {
    pub(crate) word: u8,
    pub(crate) shift: u8,
    pub(crate) val_word: u8,
    pub(crate) explicit_bit: u8,
    pub(crate) field_effects: u8,
    pub(crate) mask: u32,
    _p: PhantomData<fn() -> (T, V)>,
}

impl<T, V> Clone for Prop<T, V> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, V> Copy for Prop<T, V> {}

impl<T, V> Prop<T, V> {
    /// Bitmask in word `0` (`__explicit`) for an `#[nv_table(inherited)]` field, or `0` on
    /// non-inherited tables.
    #[inline(always)]
    pub const fn explicit_mask(self) -> u32 {
        if self.explicit_bit < 32 {
            1u32 << self.explicit_bit
        } else {
            0
        }
    }
}

impl<T: NvTable, V: ScalarField> Prop<T, V> {
    /// Constructs a scalar property handle for `T`.
    ///
    /// # Safety
    ///
    /// `(word, shift, bits)` must address a declared scalar field of `T::DESC` that does not
    /// overlap any string or resource word.
    #[doc(hidden)]
    #[inline(always)]
    pub const unsafe fn new(word: u8, shift: u8, bits: u8) -> Self {
        // SAFETY: caller upholds field-offset invariants; NO_VAL_WORD signals non-wide scalar.
        unsafe { Self::new_wide(word, shift, bits, NO_VAL_WORD) }
    }

    /// Constructs a scalar or wide-optional property handle for `T`.
    ///
    /// # Safety
    ///
    /// `(word, shift, bits, val_word)` must address a declared field of `T::DESC` that does not
    /// overlap any string or resource word.
    #[doc(hidden)]
    #[inline(always)]
    pub const unsafe fn new_wide(word: u8, shift: u8, bits: u8, val_word: u8) -> Self {
        let mask = if bits >= 32 {
            u32::MAX
        } else {
            ((1u32 << bits) - 1) << shift
        };
        Self {
            word,
            shift,
            val_word,
            explicit_bit: u8::MAX,
            field_effects: 0,
            mask,
            _p: PhantomData,
        }
    }

    /// Attaches inherited explicit-bit metadata for `#[nv_table(inherited)]` tables.
    ///
    /// # Safety
    ///
    /// `T::DESC.inherited` must be `true`, `bit < 32`, word `0` must be the hidden `__explicit`
    /// bitmask (never a string or resource word), and `field_effects` must equal
    /// `T::DESC.fields[bit as usize].effects`.
    #[doc(hidden)]
    #[inline(always)]
    pub const unsafe fn with_explicit(mut self, bit: u8, field_effects: u8) -> Self {
        self.explicit_bit = bit;
        self.field_effects = field_effects;
        self
    }

    /// Returns the primary word index (`0..32`) storing this property (or its presence bit).
    #[inline(always)]
    pub const fn word(self) -> u8 {
        self.word
    }

    /// Returns the bit shift within [`Self::word`].
    #[inline(always)]
    pub const fn shift(self) -> u8 {
        self.shift
    }

    /// Returns the secondary payload word index for wide `Option<T>` / 64-bit fields (or `NO_VAL_WORD`).
    #[inline(always)]
    pub const fn val_word(self) -> u8 {
        self.val_word
    }

    /// Returns the pre-shifted bitmask selecting this property's bits inside [`Self::word`].
    #[inline(always)]
    pub const fn mask(self) -> u32 {
        self.mask
    }

    /// Returns the 32-bit word bitmask covering every table word read or written by this property
    /// (its primary [`Self::word`], [`Self::val_word`] for wide `Option<T>`, `word + 1` for
    /// 64-bit `Wide64` fields, and word `0` (`__explicit`) for `#[nv_table(inherited)]` fields).
    #[inline(always)]
    pub const fn word_mask(self) -> u32 {
        let mut m = 1u32 << self.word;
        if self.val_word != NO_VAL_WORD {
            m |= 1u32 << self.val_word;
        }
        if matches!(V::PACK_KIND, PackKind::Wide64) {
            m |= 1u32 << (self.word + 1);
        }
        if self.explicit_bit != u8::MAX {
            m |= 1u32;
        }
        m
    }

    /// Returns the inherited explicit-bit index (`0..32`) for `#[nv_table(inherited)]` tables,
    /// or `u8::MAX` on non-inherited tables.
    #[inline(always)]
    pub const fn explicit_bit(self) -> u8 {
        self.explicit_bit
    }

    /// Reads and decodes this property's value from raw table row words `row`.
    #[inline(always)]
    pub fn get(self, row: &[Word]) -> V {
        V::read_row(
            row,
            self.word as usize,
            self.shift as u32,
            self.mask,
            self.val_word as usize,
        )
    }

    /// Encodes and writes `value` directly into a table [`RowWriter`], marking the inherited
    /// explicit bit on word 0 when `T` is `#[nv_table(inherited)]`.
    #[inline(always)]
    pub fn write(self, writer: &mut RowWriter<'_>, value: V) {
        value.write_row(
            writer,
            self.word as usize,
            self.shift as u32,
            self.mask,
            self.val_word as usize,
        );
        if self.explicit_bit != u8::MAX {
            writer.set_explicit_bit(self.explicit_bit as u32, self.field_effects);
        }
    }
}

/// Typed handle to a string field.
pub struct StrProp<T> {
    pub(crate) word: u8,
    pub(crate) explicit_bit: u8,
    pub(crate) field_effects: u8,
    _p: PhantomData<fn() -> T>,
}

impl<T> Clone for StrProp<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for StrProp<T> {}

impl<T: NvTable> StrProp<T> {
    /// Constructs a string property handle for `T`.
    ///
    /// # Safety
    ///
    /// `word` must have its bit set in `T::DESC.str_words`.
    #[doc(hidden)]
    #[inline(always)]
    pub const unsafe fn new(word: u8) -> Self {
        Self {
            word,
            explicit_bit: u8::MAX,
            field_effects: 0,
            _p: PhantomData,
        }
    }

    /// Attaches inherited explicit-bit metadata for `#[nv_table(inherited)]` tables.
    ///
    /// # Safety
    ///
    /// `T::DESC.inherited` must be `true`, `bit < 32`, word `0` must be the hidden `__explicit`
    /// bitmask (never a string or resource word), and `field_effects` must equal
    /// `T::DESC.fields[bit as usize].effects`.
    #[doc(hidden)]
    #[inline(always)]
    pub const unsafe fn with_explicit(mut self, bit: u8, field_effects: u8) -> Self {
        self.explicit_bit = bit;
        self.field_effects = field_effects;
        self
    }

    /// Returns the starting word index (`0..31`) of this two-word string span.
    #[inline(always)]
    pub const fn word(self) -> u8 {
        self.word
    }

    /// Returns the 32-bit word bitmask covering both words of this string span (plus word `0`
    /// `__explicit` on `#[nv_table(inherited)]` tables).
    #[inline(always)]
    pub const fn word_mask(self) -> u32 {
        let mut m = (1u32 << self.word) | (1u32 << (self.word + 1));
        if self.explicit_bit != u8::MAX {
            m |= 1u32;
        }
        m
    }
}

/// Typed handle to a resource field.
pub struct ResProp<T, R> {
    pub(crate) word: u8,
    pub(crate) explicit_bit: u8,
    pub(crate) field_effects: u8,
    _p: PhantomData<fn() -> (T, R)>,
}

impl<T, R> Clone for ResProp<T, R> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, R> Copy for ResProp<T, R> {}

impl<T: NvTable, R: FlatResource> ResProp<T, R> {
    /// Constructs a resource property handle for `T`.
    ///
    /// # Safety
    ///
    /// `word` must have its bit set in `T::DESC.resource_words`.
    #[doc(hidden)]
    #[inline(always)]
    pub const unsafe fn new(word: u8) -> Self {
        Self {
            word,
            explicit_bit: u8::MAX,
            field_effects: 0,
            _p: PhantomData,
        }
    }

    /// Attaches inherited explicit-bit metadata for `#[nv_table(inherited)]` tables.
    ///
    /// # Safety
    ///
    /// `T::DESC.inherited` must be `true`, `bit < 32`, word `0` must be the hidden `__explicit`
    /// bitmask (never a string or resource word), and `field_effects` must equal
    /// `T::DESC.fields[bit as usize].effects`.
    #[doc(hidden)]
    #[inline(always)]
    pub const unsafe fn with_explicit(mut self, bit: u8, field_effects: u8) -> Self {
        self.explicit_bit = bit;
        self.field_effects = field_effects;
        self
    }

    /// Returns the word index (`0..32`) storing this field's [`crate::ResourceId`].
    #[inline(always)]
    pub const fn word(self) -> u8 {
        self.word
    }

    /// Bitmask in word `0` (`__explicit`) for an `#[nv_table(inherited)]` field, or `0` on
    /// non-inherited tables.
    #[inline(always)]
    pub const fn explicit_mask(self) -> u32 {
        if self.explicit_bit < 32 { 1u32 << self.explicit_bit } else { 0 }
    }

    /// Reads this field's [`crate::ResourceId`] from raw table row words `row`.
    #[inline(always)]
    pub fn get(self, row: &[Word]) -> crate::ResourceId {
        crate::ResourceId(row.get(self.word as usize).copied().unwrap_or(0))
    }

    /// Returns the 32-bit word bitmask covering the word storing this resource id (plus word `0`
    /// `__explicit` on `#[nv_table(inherited)]` tables).
    #[inline(always)]
    pub const fn word_mask(self) -> u32 {
        let mut m = 1u32 << self.word;
        if self.explicit_bit != u8::MAX {
            m |= 1u32;
        }
        m
    }
}
