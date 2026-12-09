//! Packed scalar newtype and bitflags macros (`word_newtype!`, `word_flags!`) for [`WordValue`]
//! table fields.

/// Computes the minimum bit width needed to pack a bitmask `all_mask` (minimum 1 bit).
#[doc(hidden)]
pub const fn bitflags_width(all_mask: u32) -> u8 {
    if all_mask == 0 {
        1
    } else {
        (u32::BITS - all_mask.leading_zeros()) as u8
    }
}

/// Declares a packed `#[repr(transparent)]` scalar newtype backed by a [`crate::WordValue`]
/// primitive (`u8`, `u16`, `u32`, `i8`, `i16`, `i32`, `f32`, `bool`, etc.) and automatically
/// implements [`crate::WordValue`] by delegating bit-width, reflection kind, and bit packing to its
/// inner type.
///
/// Discrete scalar inner types derive `Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
/// Default`; `f32` newtypes derive `Debug, Clone, Copy, PartialEq, PartialOrd, Default` (omitting
/// `Eq`, `Ord`, and `Hash`).
#[macro_export]
macro_rules! word_newtype {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident($field_vis:vis f32);
    ) => {
        $(#[$meta])*
        #[repr(transparent)]
        #[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
        $vis struct $name($field_vis f32);

        $crate::__word_newtype_impl!($name, f32);
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident($field_vis:vis $inner:ty);
    ) => {
        $(#[$meta])*
        #[repr(transparent)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
        $vis struct $name($field_vis $inner);

        $crate::__word_newtype_impl!($name, $inner);
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __word_newtype_impl {
    ($name:ident, $inner:ty) => {
        impl ::core::convert::From<$inner> for $name {
            #[inline(always)]
            fn from(v: $inner) -> Self {
                Self(v)
            }
        }

        impl $crate::WordValue for $name {
            const BITS: u8 = <$inner as $crate::WordValue>::BITS;
            const KIND: $crate::__private::FieldKind = <$inner as $crate::WordValue>::KIND;
            const OPT_ENCODING: $crate::__private::OptEncoding =
                <$inner as $crate::WordValue>::OPT_ENCODING;
            const VALUES: ::core::option::Option<&'static $crate::__private::ValueSetDesc> =
                <$inner as $crate::WordValue>::VALUES;

            #[inline(always)]
            fn to_bits(self) -> u32 {
                <$inner as $crate::WordValue>::to_bits(self.0)
            }

            #[inline(always)]
            fn from_bits(bits: u32) -> Self {
                Self(<$inner as $crate::WordValue>::from_bits(bits))
            }

            #[inline(always)]
            fn to_masked_bits(self, bit_width: u32) -> u32 {
                <$inner as $crate::WordValue>::to_masked_bits(self.0, bit_width)
            }

            #[inline(always)]
            fn from_masked_bits(bits: u32, bit_width: u32) -> Self {
                Self(<$inner as $crate::WordValue>::from_masked_bits(bits, bit_width))
            }
        }
    };
}

/// Declares a packed `#[repr(transparent)]` bitflags type backed by `u8` / `u16` / `u32` that
/// wraps `nativeview_abi::define_bitflags!` and automatically implements `Default`,
/// [`crate::WordValue`], and (for `u8`/`u16`) [`crate::OptWord`] with exact compile-time bit
/// widths.
#[macro_export]
macro_rules! word_flags {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident(u8) {
            $(
                $(#[$flag_meta:meta])*
                const $flag:ident = $val:expr;
            )*
        }
    ) => {
        $crate::__private::define_bitflags! {
            $(#[$meta])*
            #[derive(Default)]
            $vis struct $name(u8) {
                $(
                    $(#[$flag_meta])*
                    const $flag = $val;
                )*
            }
        }
        $crate::__word_flags_impl!($name, u8, opt);
        $crate::__word_flags_values!($name; $($flag),*);
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident(u16) {
            $(
                $(#[$flag_meta:meta])*
                const $flag:ident = $val:expr;
            )*
        }
    ) => {
        $crate::__private::define_bitflags! {
            $(#[$meta])*
            #[derive(Default)]
            $vis struct $name(u16) {
                $(
                    $(#[$flag_meta])*
                    const $flag = $val;
                )*
            }
        }
        $crate::__word_flags_impl!($name, u16, opt);
        $crate::__word_flags_values!($name; $($flag),*);
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident(u32) {
            $(
                $(#[$flag_meta:meta])*
                const $flag:ident = $val:expr;
            )*
        }
    ) => {
        $crate::__private::define_bitflags! {
            $(#[$meta])*
            #[derive(Default)]
            $vis struct $name(u32) {
                $(
                    $(#[$flag_meta])*
                    const $flag = $val;
                )*
            }
        }
        $crate::__word_flags_impl!($name, u32, wide);
        $crate::__word_flags_values!($name; $($flag),*);
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __word_flags_values {
    ($name:ident; $($flag:ident),*) => {
        impl $name {
            /// Named flag bits mirrored to hosts as `NV_<TYPE>_<FLAG>` masks.
            pub const VALUE_SET: $crate::__private::ValueSetDesc = $crate::__private::ValueSetDesc {
                name: stringify!($name),
                flags: true,
                values: &[$((stringify!($flag), Self::$flag.bits() as u32)),*],
            };
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __word_flags_impl {
    ($name:ident, $repr:ty, opt) => {
        $crate::__word_flags_impl!($name, $repr, wide);

        #[allow(dead_code, missing_docs)]
        impl $name {
            /// Encodes `Option<Self>` with bit-0 presence (`None => 0`, `Some(f) => (bits << 1) | 1`).
            #[inline(always)]
            pub const fn opt_to_word(v: ::core::option::Option<Self>) -> u32 {
                match v {
                    ::core::option::Option::None => 0,
                    ::core::option::Option::Some(f) => {
                        (((f.bits() & Self::ALL.bits()) as u32) << 1) | 1
                    }
                }
            }
        }

        impl $crate::OptWord for $name {
            const OPT_BITS: u8 = <Self as $crate::WordValue>::BITS + 1;
            const OPT_KIND: $crate::__private::FieldKind = $crate::__private::FieldKind::U32;
            const OPT_ENCODING: $crate::__private::OptEncoding =
                $crate::__private::OptEncoding::Bit0Present;
            const VALUES: ::core::option::Option<&'static $crate::__private::ValueSetDesc> =
                ::core::option::Option::Some(&Self::VALUE_SET);

            #[inline(always)]
            fn opt_to_bits(v: ::core::option::Option<Self>) -> u32 {
                Self::opt_to_word(v)
            }

            #[inline(always)]
            fn opt_from_bits(bits: u32) -> ::core::option::Option<Self> {
                if bits & 1 == 0 {
                    ::core::option::Option::None
                } else {
                    ::core::option::Option::Some(Self::from_bits_truncate((bits >> 1) as $repr))
                }
            }
        }
    };
    ($name:ident, $repr:ty, wide) => {
        #[allow(dead_code, missing_docs)]
        impl $name {
            /// Minimum bit width required to pack all declared flags into a table word.
            pub const BITS: u8 = $crate::__private::bitflags_width(Self::ALL.bits() as u32);

            /// Encodes the declared flag bits into a `u32` word, masking undeclared bits.
            #[inline(always)]
            pub const fn to_word(self) -> u32 {
                (self.bits() as u32) & (Self::ALL.bits() as u32)
            }

            /// Decodes a `u32` word back into flags, truncating undeclared bits.
            #[inline(always)]
            pub const fn from_word(bits: u32) -> Self {
                Self::from_bits_truncate(bits as $repr)
            }
        }

        impl $crate::WordValue for $name {
            const BITS: u8 = Self::BITS;
            const KIND: $crate::__private::FieldKind = $crate::__private::FieldKind::U32;
            const VALUES: ::core::option::Option<&'static $crate::__private::ValueSetDesc> =
                ::core::option::Option::Some(&Self::VALUE_SET);

            #[inline(always)]
            fn to_bits(self) -> u32 {
                self.to_word()
            }

            #[inline(always)]
            fn from_bits(bits: u32) -> Self {
                Self::from_bits_truncate(bits as $repr)
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use nativeview_abi::table::FieldKind;

    use crate::WordValue;

    word_flags! {
        struct Deco(u8) {
            const UNDERLINE = 1 << 0;
            const OVERLINE = 1 << 1;
            const LINE_THROUGH = 1 << 2;
        }
    }

    word_flags! {
        struct SparseFlags(u8) {
            const A = 1 << 0;
            const C = 1 << 2;
        }
    }

    #[test]
    fn word_flags_are_total_and_const() {
        assert_eq!(Deco::BITS, 3);
        assert_eq!(<Option<Deco> as WordValue>::BITS, 4);
        let d = Deco::UNDERLINE | Deco::LINE_THROUGH;
        assert_eq!(Deco::from_bits(d.to_bits()), d);
        assert_eq!(Deco::from_bits(0xFF), Deco::ALL);
        assert_eq!(<Option<Deco> as WordValue>::from_bits(0), None);
        assert_eq!(
            <Option<Deco> as WordValue>::from_bits(Some(Deco::NONE).to_bits()),
            Some(Deco::NONE)
        );
        assert_eq!(
            <Option<Deco> as WordValue>::from_bits(Some(d).to_bits()),
            Some(d)
        );

        // Sparse flags must mask undeclared/reserved bits in both `to_word` and `opt_to_word`.
        let dirty = SparseFlags::from_bits_retain(0xFF);
        assert_eq!(dirty.to_word(), 0b101);
        assert_eq!(dirty.to_bits(), 0b101);
        assert_eq!(SparseFlags::opt_to_word(Some(dirty)), (0b101 << 1) | 1);
        assert_eq!(Some(dirty).to_bits(), (0b101 << 1) | 1);
        assert_eq!(
            <Option<SparseFlags> as WordValue>::from_bits(Some(dirty).to_bits()),
            Some(SparseFlags::A | SparseFlags::C)
        );
    }

    #[test]
    fn word_newtype_delegates_to_discrete_and_f32_scalars() {
        word_newtype! {
            struct SampleIdx(pub u16);
        }
        assert_eq!(<SampleIdx as WordValue>::BITS, 16);
        assert_eq!(<SampleIdx as WordValue>::KIND, FieldKind::U32);
        let v = SampleIdx::from(42u16);
        assert_eq!(v.to_bits(), 42);
        assert_eq!(SampleIdx::from_bits(42), v);
        assert_eq!(SampleIdx::from_bits(0x1_002A), SampleIdx(42));

        word_newtype! {
            struct SamplePx(pub f32);
        }
        assert_eq!(<SamplePx as WordValue>::BITS, 32);
        assert_eq!(<SamplePx as WordValue>::KIND, FieldKind::F32);
        let px = SamplePx::from(12.5f32);
        assert_eq!(px.to_bits(), 12.5f32.to_bits());
        assert_eq!(SamplePx::from_bits(12.5f32.to_bits()), px);
        assert_eq!(SamplePx::default(), SamplePx(0.0));
    }
}
