//! Core ABI type spellings, data models, width vectors, and record/field layout types.

use nativeview_abi::schema::AbiFieldDescriptor;

use crate::error::CodegenError;

/// Fixed-width scalar of the ABI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scalar {
    /// 1-byte boolean (`bool`).
    Bool,
    /// Unsigned 8-bit integer (`u8`).
    U8,
    /// Unsigned 16-bit integer (`u16`).
    U16,
    /// Unsigned 32-bit integer (`u32`).
    U32,
    /// Unsigned 64-bit integer (`u64`).
    U64,
    /// Signed 32-bit integer (`i32`).
    I32,
    /// Signed 64-bit integer (`i64`).
    I64,
    /// 32-bit IEEE 754 float (`f32`).
    F32,
    /// 64-bit IEEE 754 float (`f64`).
    F64,
    /// Pointer-sized unsigned integer (`usize`).
    Usize,
}

impl Scalar {
    pub(super) fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "bool" => Self::Bool,
            "u8" | "PrimarySlot" => Self::U8,
            "u16" | "ShortLen" => Self::U16,
            "u32" | "NodeIndex" | "Word" => Self::U32,
            "u64" => Self::U64,
            "i32" | "ZIndex" => Self::I32,
            "i64" => Self::I64,
            "f32" => Self::F32,
            "f64" => Self::F64,
            "usize" => Self::Usize,
            _ => return None,
        })
    }

    /// Size and in-struct alignment under each [`Model`].
    pub(super) fn shape(self) -> Shape {
        match self {
            Self::Bool | Self::U8 => Shape::same(1),
            Self::U16 => Shape::same(2),
            Self::U32 | Self::I32 | Self::F32 => Shape::same(4),
            Self::U64 | Self::I64 | Self::F64 => Shape {
                size: Width::same(8),
                align: Width([8, 8, 4]),
            },
            Self::Usize => Shape::POINTER,
        }
    }
}

/// The C data models NV hosts run on, in [`Width`] order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    /// 64-bit pointers.
    P64 = 0,
    /// 32-bit pointers, 8-byte-aligned 64-bit fields.
    P32 = 1,
    /// 32-bit pointers, 4-byte-aligned 64-bit fields (i386 System V).
    I386 = 2,
}

impl Model {
    /// The model of the running build.
    pub const fn host() -> Self {
        #[repr(C)]
        struct Probe {
            pad: u8,
            value: u64,
        }
        if size_of::<usize>() == 8 {
            Self::P64
        } else if std::mem::offset_of!(Probe, value) == 8 {
            Self::P32
        } else {
            Self::I386
        }
    }
}

/// One parsed ABI type spelling (`u32`, `*const NvValue`, `[u32; 5]`, `Option<NvHostInvokeFn>`,
/// `NvStrSlice`, `()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty<'a> {
    /// Rust unit type `()`.
    Unit,
    /// C `void` (`c_void`).
    Void,
    /// Fixed-width or pointer-sized ABI scalar.
    Scalar(Scalar),
    /// Raw C pointer (`*const T` or `*mut T`).
    Ptr {
        /// `true` for `*mut`, `false` for `*const`.
        mutable: bool,
        /// Unparsed pointee type spelling.
        pointee: &'a str,
    },
    /// Fixed-length inline array (`[T; N]`).
    Array {
        /// Unparsed element type spelling.
        elem: &'a str,
        /// Compile-time array element count.
        len: usize,
    },
    /// Nullable callback typedef (`Option<CallbackFn>`). Only valid when the inner name is a
    /// declared `AbiCallbackDescriptor`.
    Nullable(&'a str),
    /// Named struct, union, enum, callback, or typedef alias.
    Named(&'a str),
}

impl<'a> Ty<'a> {
    /// Parses a Rust/ABI type spelling string into a structured [`Ty`].
    pub fn parse(spelling: &'a str) -> Result<Self, CodegenError> {
        let s = spelling.trim();
        if s == "()" {
            return Ok(Self::Unit);
        }
        if s == "c_void" {
            return Ok(Self::Void);
        }
        if let Some(scalar) = Scalar::parse(s) {
            return Ok(Self::Scalar(scalar));
        }
        if let Some(pointee) = s.strip_prefix("*const ") {
            return Ok(Self::Ptr {
                mutable: false,
                pointee: pointee.trim(),
            });
        }
        if let Some(pointee) = s.strip_prefix("*mut ") {
            return Ok(Self::Ptr {
                mutable: true,
                pointee: pointee.trim(),
            });
        }
        if let Some(inner) = s.strip_prefix("Option<").and_then(|b| b.strip_suffix('>')) {
            let inner = inner.trim();
            if inner.is_empty() || inner.contains(['(', ')', '<', '>']) {
                return Err(bad_type(spelling, "unsupported `Option<...>` ABI type"));
            }
            return Ok(Self::Nullable(inner));
        }
        if let Some(body) = s.strip_prefix('[').and_then(|b| b.strip_suffix(']')) {
            let (elem, len) = body
                .split_once(';')
                .ok_or_else(|| bad_type(spelling, "array needs `[T; N]`"))?;
            let len = len
                .trim()
                .parse()
                .map_err(|_| bad_type(spelling, "array length"))?;
            return Ok(Self::Array {
                elem: elem.trim(),
                len,
            });
        }
        if !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Ok(Self::Named(s));
        }
        Err(bad_type(spelling, "unsupported ABI type spelling"))
    }
}

pub(super) fn bad_type(spelling: &str, why: &str) -> CodegenError {
    CodegenError::validation(format!("ABI type `{spelling}`: {why}"))
}

/// A size or offset under each [`Model`] (`[P64, P32, I386]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Width(pub [usize; 3]);

impl Width {
    pub(super) const fn same(n: usize) -> Self {
        Self([n; 3])
    }

    /// Returns the size or offset for `model`.
    pub const fn at(self, model: Model) -> usize {
        self.0[model as usize]
    }

    /// 64-bit value.
    pub const fn p64(self) -> usize {
        self.0[0]
    }

    /// 32-bit value (wasm32, `armeabi-v7a`, `arm64_32`): what Dart / TypeScript / Java readers use.
    pub const fn p32(self) -> usize {
        self.0[1]
    }

    /// i386 System V value.
    pub const fn i386(self) -> usize {
        self.0[2]
    }

    /// The value when every model agrees.
    pub const fn fixed(self) -> Option<usize> {
        let [a, b, c] = self.0;
        if a == b && b == c { Some(a) } else { None }
    }

    pub(super) fn zip(self, other: Self, f: impl Fn(usize, usize) -> usize) -> Self {
        Self([
            f(self.0[0], other.0[0]),
            f(self.0[1], other.0[1]),
            f(self.0[2], other.0[2]),
        ])
    }

    /// [`Self::zip`] for arithmetic that can overflow `usize`.
    pub(super) fn try_zip(
        self,
        other: Self,
        f: impl Fn(usize, usize) -> Option<usize>,
        ctx: &str,
    ) -> Result<Self, CodegenError> {
        let mut out = [0; 3];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = f(self.0[i], other.0[i])
                .ok_or_else(|| bad_type(ctx, "layout arithmetic overflows usize"))?;
        }
        Ok(Self(out))
    }
}

/// Size and alignment of one type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) size: Width,
    pub(super) align: Width,
}

impl Shape {
    pub(super) const fn same(size: usize) -> Self {
        Self {
            size: Width::same(size),
            align: Width::same(size),
        }
    }
    pub(super) const POINTER: Self = Self {
        size: Width([8, 4, 4]),
        align: Width([8, 4, 4]),
    };
}

/// One field of a [`RecordLayout`].
#[derive(Debug, Clone, Copy)]
pub struct FieldLayout<'a> {
    /// Underlying ABI field descriptor.
    pub desc: &'a AbiFieldDescriptor,
    /// Parsed field type spelling.
    pub ty: Ty<'a>,
    /// Byte offset across `[P64, P32, I386]`.
    pub offset: Width,
}

impl FieldLayout<'_> {
    /// Returns the field's identifier name.
    pub fn name(&self) -> &str {
        self.desc.name
    }
}

/// C layout of one struct or union on both pointer widths.
#[derive(Debug, Clone)]
pub struct RecordLayout<'a> {
    /// Record type name.
    pub name: &'a str,
    /// Optional documentation comment.
    pub doc: Option<&'a str>,
    /// `true` for C unions, `false` for structs.
    pub is_union: bool,
    /// Total byte size across `[P64, P32, I386]`.
    pub size: Width,
    /// Effective alignment across `[P64, P32, I386]`.
    pub align: Width,
    /// Laid-out fields in declaration order.
    pub fields: Vec<FieldLayout<'a>>,
    /// Rust `#[repr(C, align(N <= 16))]`, reproduced in C with `NV_ALIGNAS(N)` (`_Alignas` /
    /// `alignas`) whenever it exceeds some data model's natural alignment.
    pub alignas: Option<usize>,
    /// Rust `align(N)` that only aligns Rust-owned slabs (it changes no size and no containing
    /// layout), so C keeps the natural alignment Swift's ClangImporter imports as a plain value.
    pub slab_align: Option<usize>,
    /// Alignment from the fields alone (before any `alignas`).
    pub natural_align: Width,
}

impl RecordLayout<'_> {
    /// `true` when no size or offset depends on the pointer width.
    pub fn is_fixed(&self) -> bool {
        self.size.fixed().is_some() && self.fields.iter().all(|f| f.offset.fixed().is_some())
    }
}
