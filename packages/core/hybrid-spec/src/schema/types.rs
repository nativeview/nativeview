//! Hybrid FFI type system (`HybridType`, `HybridDefaultValue`, `DefaultLiteral`).

use std::borrow::Cow;
use std::collections::BTreeSet;

use crate::naming::{format_float_literal, to_pascal_case};

use super::HybridFileSpec;

/// Rich typed system shared across Hybrid modules, views, structs, enums, and events.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HybridType {
    /// Unit / void type (`()`).
    Void,
    /// Boolean (`bool`).
    Bool,
    /// Unsigned 8-bit integer (`u8`).
    U8,
    /// Unsigned 16-bit integer (`u16`).
    U16,
    /// Pointer-sized unsigned integer (`usize`).
    Usize,
    /// Signed 32-bit integer (`i32`).
    I32,
    /// Unsigned 32-bit integer (`u32`).
    U32,
    /// Signed 64-bit integer (`i64`).
    I64,
    /// Unsigned 64-bit integer (`u64`).
    U64,
    /// 32-bit IEEE 754 float (`f32`).
    F32,
    /// 64-bit IEEE 754 float (`f64`).
    F64,
    /// UTF-8 string (`String` / `&str`).
    String,
    /// Raw byte buffer (`Vec<u8>` / `&[u8]`).
    Bytes,
    /// Optional value (`Option<T>`).
    Optional(Box<HybridType>),
    /// Dynamic sequence (`Vec<T>`).
    Vec(Box<HybridType>),
    /// Fallible return type (`Result<ok, err>`).
    Result {
        /// Success payload type.
        ok: Box<HybridType>,
        /// Error type (`NvModStatus`, signed error enum, or `String`).
        err: Box<HybridType>,
    },
    /// Reference to a declared `#[nv_hybrid_struct]` or `#[nv_hybrid_union]`.
    Struct(String),
    /// Reference to a declared `#[nv_hybrid_enum]`.
    Enum(String),
    /// Reference to a declared `#[nv_hybrid_tagged_enum]` (algebraic tagged union).
    TaggedEnum(String),
    /// Heap-boxed value (`Box<T>`), used to break recursive cycles in tagged unions and structs.
    Box(Box<HybridType>),
    /// Dynamic tagged value (`NvHybridValue`).
    Value,
    /// Core module status code (`NvModStatus`).
    ModStatus,
    /// Raw immutable C pointer (`*const T`).
    ConstPtr(Box<HybridType>),
    /// Raw mutable C pointer (`*mut T`).
    MutPtr(Box<HybridType>),
    /// Fixed-length inline array (`[T; N]`).
    FixedArray {
        /// Array element type.
        elem: Box<HybridType>,
        /// Compile-time element count.
        len: usize,
    },
    /// Reference to a declared `#[nv_hybrid_alias]` opaque handle type.
    Handle(String),
}

impl HybridType {
    /// Canonical deterministic type signature used for XXH64 schema hashing.
    pub fn canonical_signature(&self) -> String {
        match self {
            Self::Void => "void".to_string(),
            Self::Bool => "bool".to_string(),
            Self::U8 => "u8".to_string(),
            Self::U16 => "u16".to_string(),
            Self::Usize => "usize".to_string(),
            Self::I32 => "i32".to_string(),
            Self::U32 => "u32".to_string(),
            Self::I64 => "i64".to_string(),
            Self::U64 => "u64".to_string(),
            Self::F32 => "f32".to_string(),
            Self::F64 => "f64".to_string(),
            Self::String => "string".to_string(),
            Self::Bytes => "bytes".to_string(),
            Self::Optional(inner) => format!("opt<{}>", inner.canonical_signature()),
            Self::Vec(inner) => format!("vec<{}>", inner.canonical_signature()),
            Self::Result { ok, err } => {
                format!(
                    "result<{},{}>",
                    ok.canonical_signature(),
                    err.canonical_signature()
                )
            }
            Self::Struct(name) => format!("struct:{name}"),
            Self::Enum(name) => format!("enum:{name}"),
            Self::TaggedEnum(name) => format!("tagged_enum:{name}"),
            Self::Box(inner) => format!("box<{}>", inner.canonical_signature()),
            Self::Value => "nv_value".to_string(),
            Self::ModStatus => "nv_mod_status".to_string(),
            Self::ConstPtr(inner) => format!("*const {}", inner.canonical_signature()),
            Self::MutPtr(inner) => format!("*mut {}", inner.canonical_signature()),
            Self::FixedArray { elem, len } => format!("[{};{len}]", elem.canonical_signature()),
            Self::Handle(name) => format!("handle:{name}"),
        }
    }

    /// True if this type is a fixed-size C-ABI scalar or POD struct that can be passed
    /// directly by value across C11/C++20/Rust/Swift/Dart FFI without serialization.
    pub fn is_pod(&self, file: &HybridFileSpec) -> bool {
        match self {
            Self::Bool
            | Self::U8
            | Self::U16
            | Self::Usize
            | Self::I32
            | Self::U32
            | Self::I64
            | Self::U64
            | Self::F32
            | Self::F64
            | Self::Enum(_)
            | Self::ModStatus => true,
            Self::Struct(name) => file.find_struct(name).is_some_and(|s| s.is_pod(file)),
            Self::FixedArray { elem, .. } => elem.is_pod(file),
            Self::Void
            | Self::String
            | Self::Bytes
            | Self::Optional(_)
            | Self::Vec(_)
            | Self::TaggedEnum(_)
            | Self::Box(_)
            | Self::Result { .. }
            | Self::Value
            | Self::ConstPtr(_)
            | Self::MutPtr(_)
            | Self::Handle(_) => false,
        }
    }

    /// True if the generated Rust type supports deriving `Eq` and `Hash` transitively.
    pub fn supports_eq_and_hash(&self, file: &HybridFileSpec) -> bool {
        self.supports_eq_and_hash_inner(file, &mut BTreeSet::new())
    }

    pub(crate) fn supports_eq_and_hash_inner<'a>(
        &'a self,
        file: &'a HybridFileSpec,
        visited: &mut BTreeSet<&'a str>,
    ) -> bool {
        match self {
            Self::Void
            | Self::Bool
            | Self::U8
            | Self::U16
            | Self::Usize
            | Self::I32
            | Self::U32
            | Self::I64
            | Self::U64
            | Self::String
            | Self::Bytes
            | Self::Enum(_)
            | Self::ModStatus => true,
            Self::Optional(inner)
            | Self::Vec(inner)
            | Self::Box(inner)
            | Self::FixedArray { elem: inner, .. } => {
                inner.supports_eq_and_hash_inner(file, visited)
            }
            Self::Result { ok, err } => {
                ok.supports_eq_and_hash_inner(file, visited)
                    && err.supports_eq_and_hash_inner(file, visited)
            }
            Self::Struct(name) => file
                .find_struct(name)
                .is_some_and(|s| s.supports_eq_and_hash_inner(file, visited)),
            Self::TaggedEnum(name) => file
                .find_tagged_enum(name)
                .is_some_and(|te| te.supports_eq_and_hash_inner(file, visited)),
            Self::Handle(name) => file.is_serializable_handle(name),
            Self::F32
            | Self::F64
            | Self::Value
            | Self::ConstPtr(_)
            | Self::MutPtr(_) => false,
        }
    }

    /// True if the generated Rust type supports deriving or synthesizing `Default` transitively.
    pub fn supports_default(&self, file: &HybridFileSpec) -> bool {
        self.supports_default_inner(file, &mut BTreeSet::new())
    }

    pub(crate) fn supports_default_inner<'a>(
        &'a self,
        file: &'a HybridFileSpec,
        visited: &mut BTreeSet<&'a str>,
    ) -> bool {
        match self {
            Self::Void
            | Self::Bool
            | Self::U8
            | Self::U16
            | Self::Usize
            | Self::I32
            | Self::U32
            | Self::I64
            | Self::U64
            | Self::F32
            | Self::F64
            | Self::String
            | Self::Bytes
            | Self::Optional(_)
            | Self::Vec(_)
            | Self::Enum(_)
            | Self::Value => true,
            Self::FixedArray { elem, .. } | Self::Box(elem) => {
                elem.supports_default_inner(file, visited)
            }
            Self::Struct(name) => file
                .find_struct(name)
                .is_some_and(|s| s.supports_default_inner(file, visited)),
            Self::TaggedEnum(_)
            | Self::ModStatus
            | Self::Result { .. }
            | Self::ConstPtr(_)
            | Self::MutPtr(_)
            | Self::Handle(_) => false,
        }
    }

    /// The dimensions of a (nested) `[T; N]`, outermost first, and its innermost element:
    /// `[[u32; 2]; 3]` is `([3, 2], u32)`; any other type is `([], self)`.
    pub fn fixed_array_dims(&self) -> (Vec<usize>, &HybridType) {
        let mut dims = Vec::new();
        let mut elem = self;
        while let Self::FixedArray { elem: inner, len } = elem {
            dims.push(*len);
            elem = inner;
        }
        (dims, elem)
    }

    /// True if this type is a `Result<_, _>`.
    pub fn is_result(&self) -> bool {
        matches!(self, Self::Result { .. })
    }

    /// Collects all referenced user struct and enum names into `structs` and `enums`.
    pub fn collect_refs(&self, structs: &mut BTreeSet<String>, enums: &mut BTreeSet<String>) {
        match self {
            Self::Struct(name) => {
                structs.insert(name.clone());
            }
            Self::Enum(name) => {
                enums.insert(name.clone());
            }
            Self::Optional(inner)
            | Self::Vec(inner)
            | Self::Box(inner)
            | Self::ConstPtr(inner)
            | Self::MutPtr(inner)
            | Self::FixedArray { elem: inner, .. } => inner.collect_refs(structs, enums),
            Self::Result { ok, err } => {
                ok.collect_refs(structs, enums);
                err.collect_refs(structs, enums);
            }
            _ => {}
        }
    }

    /// Collects all referenced user structs, enums, tagged enums, and handle aliases.
    pub fn collect_all_refs(
        &self,
        structs: &mut BTreeSet<String>,
        enums: &mut BTreeSet<String>,
        tagged_enums: &mut BTreeSet<String>,
        handles: &mut BTreeSet<String>,
    ) {
        match self {
            Self::Struct(name) => {
                structs.insert(name.clone());
            }
            Self::Enum(name) => {
                enums.insert(name.clone());
            }
            Self::TaggedEnum(name) => {
                tagged_enums.insert(name.clone());
            }
            Self::Handle(name) => {
                handles.insert(name.clone());
            }
            Self::Optional(inner)
            | Self::Vec(inner)
            | Self::Box(inner)
            | Self::ConstPtr(inner)
            | Self::MutPtr(inner)
            | Self::FixedArray { elem: inner, .. } => {
                inner.collect_all_refs(structs, enums, tagged_enums, handles)
            }
            Self::Result { ok, err } => {
                ok.collect_all_refs(structs, enums, tagged_enums, handles);
                err.collect_all_refs(structs, enums, tagged_enums, handles);
            }
            _ => {}
        }
    }

    /// Deterministic C-ABI option wrapper suffix for POD optional types (`Optional<T>`).
    /// Returns `Some("I64")`, `Some("Vec2")`, etc. when `self` is a POD inner type.
    pub fn pod_opt_suffix(&self) -> Option<Cow<'static, str>> {
        match self {
            Self::Bool => Some(Cow::Borrowed("Bool")),
            Self::U8 => Some(Cow::Borrowed("U8")),
            Self::U16 => Some(Cow::Borrowed("U16")),
            Self::Usize => Some(Cow::Borrowed("Usize")),
            Self::I32 => Some(Cow::Borrowed("I32")),
            Self::U32 => Some(Cow::Borrowed("U32")),
            Self::I64 => Some(Cow::Borrowed("I64")),
            Self::U64 => Some(Cow::Borrowed("U64")),
            Self::F32 => Some(Cow::Borrowed("F32")),
            Self::F64 => Some(Cow::Borrowed("F64")),
            Self::ModStatus => Some(Cow::Borrowed("ModStatus")),
            Self::Enum(name) | Self::Struct(name) => Some(Cow::Owned(to_pascal_case(name))),
            _ => None,
        }
    }

    /// Returns the deterministic C-ABI option wrapper suffix if and only if `self` is a valid
    /// POD type in `file` with a direct `NvHybridOpt<Suffix>` representation.
    pub fn pod_opt_suffix_for(&self, file: &HybridFileSpec) -> Option<Cow<'static, str>> {
        self.is_pod(file).then(|| self.pod_opt_suffix()).flatten()
    }

    /// Returns the deterministic C-ABI option wrapper suffix if and only if `self` is
    /// `HybridType::Optional(inner)` where `inner` is a valid POD type in `file`.
    pub fn optional_pod_suffix(&self, file: &HybridFileSpec) -> Option<Cow<'static, str>> {
        match self {
            Self::Optional(inner) => inner.pod_opt_suffix_for(file),
            _ => None,
        }
    }
}

/// Typed literal default value for a `#[prop(default = ...)]` on a `HybridView`.
#[derive(Debug, Clone, PartialEq)]
pub enum HybridDefaultValue {
    /// Boolean literal (`true` / `false`).
    Bool(bool),
    /// Signed 64-bit integer literal.
    Int(i64),
    /// Unsigned 64-bit integer literal.
    UInt(u64),
    /// Floating-point literal.
    Float(f64),
    /// UTF-8 string literal.
    String(String),
    /// Enum variant literal (`EnumName::Variant`).
    EnumVariant {
        /// Declared enum name.
        enum_name: String,
        /// Declared variant name.
        variant: String,
    },
    /// `None` literal for optional props.
    None,
}

impl HybridDefaultValue {
    /// Canonical deterministic string signature used for XXH64 schema hashing.
    pub fn canonical_signature(&self) -> String {
        match self {
            Self::Bool(v) => format!("bool:{v}"),
            Self::Int(v) => format!("int:{v}"),
            Self::UInt(v) => format!("uint:{v}"),
            Self::Float(v) => format!("float:{:016x}", v.to_bits()),
            Self::String(v) => format!("str:{v}"),
            Self::EnumVariant { enum_name, variant } => format!("enum:{enum_name}::{variant}"),
            Self::None => "none".to_string(),
        }
    }

    /// The default as a [`DefaultLiteral`] of the prop type `ty`.
    pub fn literal(&self, ty: &HybridType) -> DefaultLiteral<'_> {
        match (self, ty) {
            (Self::Bool(b), _) => DefaultLiteral::Scalar(b.to_string()),
            (Self::Int(i), HybridType::F32 | HybridType::F64) => {
                DefaultLiteral::Scalar(format!("{i}.0"))
            }
            (Self::Int(i), _) => DefaultLiteral::Scalar(i.to_string()),
            (Self::UInt(u), HybridType::F32 | HybridType::F64) => {
                DefaultLiteral::Scalar(format!("{u}.0"))
            }
            (Self::UInt(u), _) => DefaultLiteral::Scalar(u.to_string()),
            (Self::Float(f), _) => DefaultLiteral::Scalar(format_float_literal(*f)),
            (Self::String(s), _) => DefaultLiteral::String(s),
            (Self::EnumVariant { enum_name, variant }, _) => {
                DefaultLiteral::EnumVariant { enum_name, variant }
            }
            (Self::None, _) => DefaultLiteral::None,
        }
    }
}

/// A prop default: a `Scalar` literal shared by the Dart, Rust, and Swift targets (`true`, bare
/// integers, `.0` for an integer default of a float, `format_float_literal`), or a kind each
/// target spells itself.
pub enum DefaultLiteral<'a> {
    /// Pre-formatted boolean, integer, or floating-point literal.
    Scalar(String),
    /// Unescaped UTF-8 string literal content.
    String(&'a str),
    /// Enum variant reference (`enum_name::variant`).
    EnumVariant {
        /// Declared enum name.
        enum_name: &'a str,
        /// Declared variant name.
        variant: &'a str,
    },
    /// Absent optional value (`None`).
    None,
}
