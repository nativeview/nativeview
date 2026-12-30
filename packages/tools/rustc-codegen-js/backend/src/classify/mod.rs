//! Whole-program fixed-point type classification for the hybrid memory model.
//!
//! Given the merged [`TypeTable`] of a program and the [`ByteSeed`]s collected from its
//! **reachable** items only, [`classify_program`] computes the minimal [`ByteSet`] of types
//! that must live in linear `ArrayBuffer` memory. Every other type stays an idiomatic JS value.
//!
//! # Propagation rules
//!
//! 1. **Seeds**: every non-ZST type named by a reachable [`ByteSeed`] enters `B`.
//! 2. **Downward containment (inline fields only)**: if `S ∈ B`, every non-ZST inline field of
//!    `S` (struct, union, tuple, closure, enum/coroutine variant, array element, slice element)
//!    enters `B`, **stopping at pointer/scalar/fieldless-enum boundaries** (`TypeKind::Ptr`,
//!    `TypeKind::Scalar`, `EnumJsRepr::Number`, and fieldless / all-ZST-field `EnumJsRepr::Tag`)
//!    and at a slice of them: `[u8]` and `str` have no storage of their own, only views of someone
//!    else's, so one struct that ends in a `[u8]` says nothing about the others that do.
//!    A pointer to an Object-model type `U ∉ B` stored inside `S ∈ B` is encoded as a 32-bit
//!    handle via `__rt.handle_of` / `__rt.from_handle`, so putting `&Widget` or `Box<Widget>`
//!    into a byte-backed struct never forces `Widget` into linear memory.
//! 3. **Transparent wrapper equivalence**: if `W` is a transparent wrapper over `F`
//!    (`MaybeUninit<T>`, `ManuallyDrop<T>`, newtype), `W ∈ B ⇔ F ∈ B`. Note that for `Box<T>`
//!    and `NonNull<T>`, `F` is `Ptr { pointee: T }`, which does *not* pull `T` into `B`.
//! 4. **Array consistency**: if `T ∈ B`, any `[T; N]` in the type table enters `B` so arrays
//!    of byte-backed elements are contiguous in linear memory.

use std::collections::{BTreeSet, HashMap, VecDeque};

use crate::ir::types::EnumJsRepr;
use crate::ir::{ByteSeed, TypeId, TypeInfo, TypeKind, TypeTable};

mod report;
mod scalar_enum;

pub(crate) use report::format_byteset_report;
pub(crate) use scalar_enum::{
    ScalarNicheEnum, ScalarNichePayload, is_scalar_tag_enum, scalar_niche_enum,
};

/// The set of monomorphic types that must use the linear `ArrayBuffer` representation.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ByteSet {
    pub(super) types: BTreeSet<TypeId>,
}

impl ByteSet {
    pub(crate) fn contains(&self, id: TypeId) -> bool {
        self.types.contains(&id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.types.len()
    }

    fn insert(&mut self, id: TypeId) -> bool {
        self.types.insert(id)
    }
}

/// Computes the minimal [`ByteSet`] for a linked program.
pub(crate) fn classify_program(table: &TypeTable, seeds: &[ByteSeed]) -> ByteSet {
    let inline_parents = build_inline_parents(table);
    classify_with_parents(table, &inline_parents, seeds)
}

/// Summary counts for `-C llvm-args=js-byteset-report=on`.
pub(crate) struct ByteSetReportCounts {
    pub(crate) total_fns: usize,
    pub(crate) hybrid_fns: usize,
    pub(crate) total_items: usize,
    pub(crate) hybrid_items: usize,
}

pub(super) fn build_inline_parents(table: &TypeTable) -> HashMap<TypeId, Vec<TypeId>> {
    let mut inline_parents: HashMap<TypeId, Vec<TypeId>> = HashMap::new();
    for (&id, info) in &table.types {
        for child in inline_children(info) {
            if !is_pointer_or_scalar_boundary(table, child) {
                inline_parents.entry(child).or_default().push(id);
            }
        }
        if let Some(inner) = transparent_inner(info)
            && !is_pointer_or_scalar_boundary(table, inner)
        {
            inline_parents.entry(inner).or_default().push(id);
        }
    }
    inline_parents
}

fn classify_with_parents(
    table: &TypeTable,
    inline_parents: &HashMap<TypeId, Vec<TypeId>>,
    seeds: &[ByteSeed],
) -> ByteSet {
    let mut set = ByteSet::default();
    let mut queue = VecDeque::new();
    // Never enqueue ZSTs, bare scalars, pointers, fieldless/all-ZST-field enums, or transparent
    // wrappers over them: scalars and fieldless enums cross linear memory by value (and live views
    // when borrowed), and pointers cross via the 32-bit handle table.
    let enqueue = |id: TypeId, set: &mut ByteSet, queue: &mut VecDeque<TypeId>| {
        let Some(info) = table.get(id) else { return };
        if info.is_zst || is_pointer_or_scalar_boundary(table, id) {
            return;
        }
        if set.insert(id) {
            queue.push_back(id);
        }
    };
    let mut aliases: HashMap<TypeId, Vec<TypeId>> = HashMap::new();
    for &seed in seeds {
        match seed {
            ByteSeed::Transmute { from, to } => {
                if !is_scalar(table, from) || !is_scalar(table, to) {
                    enqueue(from, &mut set, &mut queue);
                    enqueue(to, &mut set, &mut queue);
                }
            }
            ByteSeed::PtrCast { from, to } => {
                enqueue(from, &mut set, &mut queue);
                enqueue(to, &mut set, &mut queue);
            }
            ByteSeed::ByteIntrinsic { ty } | ByteSeed::MultiFieldUnion { ty } => {
                enqueue(ty, &mut set, &mut queue);
            }
            ByteSeed::Alias { from, to } => {
                aliases.entry(from).or_default().push(to);
                aliases.entry(to).or_default().push(from);
            }
        }
    }
    while let Some(id) = queue.pop_front() {
        let Some(info) = table.get(id) else { continue };
        for child in inline_children(info) {
            if !is_pointer_or_scalar_boundary(table, child) {
                enqueue(child, &mut set, &mut queue);
            }
        }
        if let Some(inner) = transparent_inner(info)
            && !is_pointer_or_scalar_boundary(table, inner)
        {
            enqueue(inner, &mut set, &mut queue);
        }
        for others in [inline_parents.get(&id), aliases.get(&id)].into_iter().flatten() {
            for &other in others {
                enqueue(other, &mut set, &mut queue);
            }
        }
    }
    set
}

pub(super) fn transparent_inner(info: &TypeInfo) -> Option<TypeId> {
    match &info.kind {
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            fields.get(*idx).map(|f| f.ty)
        }
        _ => None,
    }
}

pub(super) fn peel_transparent_id(table: &TypeTable, mut id: TypeId) -> TypeId {
    for _ in 0..16 {
        let Some(info) = table.get(id) else { break };
        if let Some(inner) = transparent_inner(info) {
            id = inner;
        } else {
            break;
        }
    }
    id
}

pub(super) fn is_scalar(table: &TypeTable, id: TypeId) -> bool {
    let peeled = peel_transparent_id(table, id);
    matches!(table.get(peeled).map(|info| &info.kind), Some(TypeKind::Scalar(_)))
}

fn is_pointer_or_scalar_boundary(table: &TypeTable, id: TypeId) -> bool {
    let peeled = peel_transparent_id(table, id);
    let Some(info) = table.get(peeled) else { return false };
    if let TypeKind::Slice(elem) = info.kind {
        return is_pointer_or_scalar_boundary(table, elem);
    }
    matches!(
        &info.kind,
        TypeKind::Ptr { .. }
            | TypeKind::Scalar(_)
            | TypeKind::Enum { js_repr: EnumJsRepr::Number, .. }
            | TypeKind::Str
            | TypeKind::DynTrait
            | TypeKind::Zst
    ) || is_scalar_tag_enum(table, peeled)
}

pub(super) fn inline_children(info: &TypeInfo) -> Vec<TypeId> {
    match &info.kind {
        TypeKind::Array { elem, .. } | TypeKind::Slice(elem) => vec![*elem],
        TypeKind::Struct { fields, .. }
        | TypeKind::Union { fields, .. }
        | TypeKind::Tuple { fields } => fields.iter().map(|f| f.ty).collect(),
        TypeKind::Closure { upvars } => upvars.iter().map(|f| f.ty).collect(),
        TypeKind::Enum { variants, .. } | TypeKind::Coroutine { variants, .. } => {
            variants.iter().flat_map(|v| v.fields.iter().map(|f| f.ty)).collect()
        }
        TypeKind::Zst
        | TypeKind::Scalar(_)
        | TypeKind::Ptr { .. }
        | TypeKind::Str
        | TypeKind::DynTrait
        | TypeKind::Opaque => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
