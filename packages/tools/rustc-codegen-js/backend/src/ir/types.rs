//! Canonical monomorphic type and layout descriptions, independent of `TyCtxt`.
//!
//! Every monomorphic type is keyed by a deterministic `TypeId(xxh64)` derived from its
//! structural identity, so identical types interned in separate crates (`core`, `alloc`, user
//! crates) unify automatically when `TypeTable`s are merged at link time.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Canonical cross-crate identifier for a monomorphic Rust type.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub(crate) struct TypeId(pub(crate) u64);

/// All monomorphic types referenced by a crate or linked program.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct TypeTable {
    pub(crate) types: BTreeMap<TypeId, TypeInfo>,
}

impl TypeTable {
    #[cfg(test)]
    pub(crate) fn insert(&mut self, id: TypeId, info: TypeInfo) {
        self.types.entry(id).or_insert(info);
    }

    pub(crate) fn get(&self, id: TypeId) -> Option<&TypeInfo> {
        self.types.get(&id)
    }

    /// Merges another crate's type table into this one.
    pub(crate) fn merge(&mut self, other: TypeTable) {
        for (id, info) in other.types {
            self.types.entry(id).or_insert(info);
        }
    }
}

/// Complete layout and representation metadata for one monomorphic type.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct TypeInfo {
    /// Target size in bytes (0 for ZSTs and unsized types).
    pub(crate) size: u32,
    /// Target alignment in bytes.
    pub(crate) align: u32,
    pub(crate) is_sized: bool,
    pub(crate) is_zst: bool,
    /// Whether the Object model represents `&T` as the JS object itself (vs. a `{ buf, off }` slot).
    pub(crate) is_indirect_js: bool,
    pub(crate) kind: TypeKind,
}

/// Structural kind of a monomorphic type.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum TypeKind {
    Zst,
    Scalar(ScalarKind),
    /// A thin or fat pointer (`&T`, `&mut T`, `*const T`, `*mut T`).
    Ptr {
        pointee: TypeId,
        is_raw: bool,
        is_mut: bool,
    },
    Str,
    Slice(TypeId),
    Array {
        elem: TypeId,
        len: u64,
    },
    Struct {
        fields: Vec<FieldLayout>,
        /// Index into `fields` when this struct is a transparent single-field wrapper
        /// (`repr(transparent)`, `Box<T>`, or layout-identical newtype).
        transparent_field: Option<usize>,
        /// Index into `fields` when the last field is unsized (`RcInner<[T]>`).
        unsized_tail: Option<usize>,
        /// True iff this struct is `alloc::rc::RcInner` or `alloc::sync::ArcInner`.
        is_rc_inner: bool,
    },
    Union {
        fields: Vec<FieldLayout>,
        /// Index into `fields` when this union has exactly one non-ZST field (`MaybeUninit<T>`).
        transparent_field: Option<usize>,
    },
    Enum {
        js_repr: EnumJsRepr,
        /// The type of the discriminants.
        discr: Int,
        byte_layout: EnumByteLayout,
        variants: Vec<VariantLayout>,
    },
    Tuple {
        fields: Vec<FieldLayout>,
    },
    Closure {
        upvars: Vec<FieldLayout>,
    },
    Coroutine {
        byte_layout: EnumByteLayout,
        variants: Vec<VariantLayout>,
    },
    DynTrait,
    /// Fallback for exotic/unlayoutable types.
    Opaque,
}

/// An integer type. What its values are in JavaScript is a matter of [`crate::numeric`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Int {
    pub(crate) bits: u16,
    pub(crate) signed: bool,
}

/// Primitive scalar representation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum ScalarKind {
    Int(Int),
    Float { bits: u16 },
    Bool,
    Char,
    FnPtr,
}

/// One field inside a struct, union, tuple, closure, or enum variant.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct FieldLayout {
    pub(crate) name: String,
    pub(crate) ty: TypeId,
    /// Byte offset from the start of the enclosing aggregate.
    pub(crate) offset: u32,
}

/// How an enum is represented in the Object model (mirrors `value::EnumRepr`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum EnumJsRepr {
    Number,
    Tag { fieldless: bool },
    State,
}

/// How an enum's tag/discriminant is laid out in linear memory (mirrors `rustc_abi::Variants`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum EnumByteLayout {
    Empty,
    Single {
        variant: u32,
    },
    Direct {
        tag_offset: u32,
        tag_size: u8,
        tag_signed: bool,
    },
    Niche {
        tag_offset: u32,
        tag_size: u8,
        untagged_variant: u32,
        niche_start: u32,
        niche_end: u32,
        niche_value_start: u128,
    },
}

/// What enums and coroutines have in common: one of several variants is there at a time.
#[derive(Clone, Copy)]
pub(crate) struct Tagged<'a> {
    pub(crate) js_repr: EnumJsRepr,
    /// The type of the discriminants, which the tag in memory may be narrower or wider than.
    pub(crate) discr: Int,
    pub(crate) byte_layout: &'a EnumByteLayout,
    pub(crate) variants: &'a [VariantLayout],
}

impl TypeKind {
    pub(crate) fn tagged(&self) -> Option<Tagged<'_>> {
        match self {
            TypeKind::Enum { js_repr, discr, byte_layout, variants } => {
                Some(Tagged { js_repr: *js_repr, discr: *discr, byte_layout, variants })
            }
            TypeKind::Coroutine { byte_layout, variants } => {
                Some(Tagged { js_repr: EnumJsRepr::State, discr: Int::U32, byte_layout, variants })
            }
            _ => None,
        }
    }
}

/// One variant of an enum or coroutine.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct VariantLayout {
    pub(crate) name: String,
    /// The bit pattern of the discriminant.
    pub(crate) discr: u128,
    pub(crate) fields: Vec<FieldLayout>,
}

/// A byte-observing operation recorded inside an item during MIR extraction.
///
/// Seeds are attached per item so unreachable items (e.g. dead fast paths in `core`) do not
/// force unrelated types into linear memory.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub(crate) enum ByteSeed {
    /// Non-value-compatible `transmute::<from, to>`.
    Transmute { from: TypeId, to: TypeId },
    /// Incompatible pointer cast `*const from -> *const to` (e.g. `align_to`, `as_chunks`,
    /// heterogeneous raw allocations like `hashbrown`, or `MaybeUninit<T>` scratch reuse), or one
    /// of pointers to those.
    PtrCast { from: TypeId, to: TypeId },
    /// Byte-observing memory intrinsic (`raw_eq` on non-scalar aggregate, non-zero `write_bytes`,
    /// unaligned load/store).
    ByteIntrinsic { ty: TypeId },
    /// Multi-field `union` (not a transparent single-non-ZST union like `MaybeUninit<T>`).
    MultiFieldUnion { ty: TypeId },
    /// A pointer to one is used as a pointer to the other as it is. That asks for no bytes, but if
    /// one of the two is in linear memory, the other one has to be there, too.
    Alias { from: TypeId, to: TypeId },
}

impl ByteSeed {
    /// Whether this puts something into linear memory by itself.
    pub(crate) fn needs_bytes(&self) -> bool {
        !matches!(self, Self::Alias { .. })
    }
}
