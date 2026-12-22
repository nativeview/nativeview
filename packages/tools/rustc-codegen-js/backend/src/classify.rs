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
//!    enters `B`, **stopping at pointer boundaries** (`TypeKind::Ptr`). A pointer to an
//!    Object-model type `U ∉ B` stored inside `S ∈ B` is encoded as a 32-bit handle via
//!    `__rt.handle_of` / `__rt.from_handle`, so putting `&Widget` or `Box<Widget>` into a
//!    `HashMap` never forces `Widget` into linear memory.
//! 3. **Transparent wrapper equivalence**: if `W` is a transparent wrapper over `F`
//!    (`MaybeUninit<T>`, `ManuallyDrop<T>`, newtype), `W ∈ B ⇔ F ∈ B`. Note that for `Box<T>`
//!    and `NonNull<T>`, `F` is `Ptr { pointee: T }`, which does *not* pull `T` into `B`.
//! 4. **Array consistency**: if `T ∈ B`, any `[T; N]` in the type table enters `B` so arrays
//!    of byte-backed elements are contiguous in linear memory.

use std::collections::{BTreeSet, VecDeque};

use crate::ir::{ByteSeed, TypeId, TypeInfo, TypeKind, TypeTable};

/// The set of monomorphic types that must use the linear `ArrayBuffer` representation.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ByteSet {
    types: BTreeSet<TypeId>,
}

impl ByteSet {
    pub(crate) fn contains(&self, id: TypeId) -> bool {
        self.types.contains(&id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.types.len()
    }

    fn insert(&mut self, id: TypeId) -> bool {
        self.types.insert(id)
    }
}

/// Computes the minimal [`ByteSet`] for a linked program.
pub(crate) fn classify_program(table: &TypeTable, seeds: &[ByteSeed]) -> ByteSet {
    let mut set = ByteSet::default();
    let mut queue = VecDeque::new();

    let enqueue = |id: TypeId, set: &mut ByteSet, queue: &mut VecDeque<TypeId>| {
        let Some(info) = table.get(id) else { return };
        if info.is_zst {
            return;
        }
        if set.insert(id) {
            queue.push_back(id);
        }
    };

    for &seed in seeds {
        match seed {
            ByteSeed::Transmute { from, to } => {
                // Scalar-to-scalar transmutes (e.g. `f32::to_bits`, `u32::from_bits`)
                // are lowered by-value through a scratch slot without taking addresses.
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
        }
    }

    // Reverse index for upward propagation:
    // Any composite (struct, union, enum, tuple, closure, array) that contains an inline
    // field `child ∈ B` must also enter `B` so returning the composite by value never leaves
    // a dangling linear stack pointer inside an Object-model shell. Pointer boundaries still
    // stop propagation via the 32-bit handle table.
    // Rule 4 (Array & Slice consistency): if a scalar `T ∈ B`, `[T; N]` and `[T]` also enter `B`
    // so unsizing `&[T; N]` -> `&[T]` -> `*const T` stays in linear memory.
    let mut inline_parents: std::collections::HashMap<TypeId, Vec<TypeId>> =
        std::collections::HashMap::new();

    for (&id, info) in &table.types {
        let is_array_or_slice = matches!(info.kind, TypeKind::Array { .. } | TypeKind::Slice(_));
        for child in inline_children(info) {
            let stop = if is_array_or_slice {
                is_pointer_boundary(table, child)
            } else {
                is_pointer_or_scalar_boundary(table, child)
            };
            if !stop {
                inline_parents.entry(child).or_default().push(id);
            }
        }
        if let Some(inner) = transparent_inner(info)
            && !is_pointer_or_scalar_boundary(table, inner)
        {
            inline_parents.entry(inner).or_default().push(id);
        }
    }

    while let Some(id) = queue.pop_front() {
        let Some(info) = table.get(id) else { continue };

        // 1. Downward containment: inline composite fields only (stop at `Ptr` and `Scalar`).
        // Scalars have the same JS value representation in both models and are loaded/stored
        // directly by `lower/mem.rs` without needing to enter `ByteSet`.
        for child in inline_children(info) {
            if !is_pointer_or_scalar_boundary(table, child) {
                enqueue(child, &mut set, &mut queue);
            }
        }

        // 2. Transparent wrapper downward (`W ∈ B => F ∈ B`).
        if let Some(inner) = transparent_inner(info)
            && !is_pointer_or_scalar_boundary(table, inner)
        {
            enqueue(inner, &mut set, &mut queue);
        }

        // 3. Upward inline-field containment (`F ∈ B => enclosing S ∈ B`).
        if let Some(parents) = inline_parents.get(&id) {
            for &parent in parents {
                enqueue(parent, &mut set, &mut queue);
            }
        }
    }

    set
}

fn transparent_inner(info: &TypeInfo) -> Option<TypeId> {
    match &info.kind {
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            fields.get(*idx).map(|f| f.ty)
        }
        _ => None,
    }
}

fn is_scalar(table: &TypeTable, id: TypeId) -> bool {
    matches!(table.get(id).map(|info| &info.kind), Some(TypeKind::Scalar(_)))
}

fn is_pointer_boundary(table: &TypeTable, id: TypeId) -> bool {
    matches!(
        table.get(id).map(|info| &info.kind),
        Some(TypeKind::Ptr { .. } | TypeKind::Str | TypeKind::DynTrait)
    )
}

fn is_pointer_or_scalar_boundary(table: &TypeTable, id: TypeId) -> bool {
    matches!(
        table.get(id).map(|info| &info.kind),
        Some(
            TypeKind::Ptr { .. }
                | TypeKind::Scalar(_)
                | TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, .. }
                | TypeKind::Str
                | TypeKind::DynTrait
        )
    )
}

fn inline_children(info: &TypeInfo) -> Vec<TypeId> {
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
mod tests {
    use super::*;
    use crate::ir::types::{FieldLayout, ScalarKind};

    fn scalar(bits: u16, signed: bool) -> TypeInfo {
        let bytes = u32::from(bits / 8);
        TypeInfo {
            size: bytes,
            align: bytes.max(1),
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Int { bits, signed }),
        }
    }

    fn ptr(pointee: TypeId) -> TypeInfo {
        TypeInfo {
            size: 4,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Ptr { pointee, is_raw: true, is_mut: true },
        }
    }

    fn struct_of(fields: Vec<(&str, TypeId, u32)>, size: u32, transparent: Option<usize>) -> TypeInfo {
        TypeInfo {
            size,
            align: 4,
            is_sized: true,
            is_zst: size == 0,
            is_indirect_js: transparent.is_none(),
            kind: TypeKind::Struct {
                fields: fields
                    .into_iter()
                    .map(|(n, ty, offset)| FieldLayout { name: n.to_owned(), ty, offset })
                    .collect(),
                transparent_field: transparent,
                unsized_tail: None,
            },
        }
    }

    #[test]
    fn pointer_boundary_isolates_object_types_via_handle_table() {
        let mut table = TypeTable::default();
        let u32_id = TypeId(1);
        let widget_id = TypeId(2);
        let ptr_widget_id = TypeId(3);
        let bucket_id = TypeId(4);

        table.insert(u32_id, scalar(32, false));
        table.insert(widget_id, struct_of(vec![("id", u32_id, 0)], 4, None));
        table.insert(ptr_widget_id, ptr(widget_id));
        table.insert(
            bucket_id,
            struct_of(vec![("key", u32_id, 0), ("val", ptr_widget_id, 4)], 8, None),
        );

        let set = classify_program(&table, &[ByteSeed::ByteIntrinsic { ty: bucket_id }]);
        assert!(set.contains(bucket_id));
        // Scalars are not propagated into `ByteSet` via downward containment.
        assert!(!set.contains(u32_id));
        // `Widget` stays in the Object model; `bucket.val` is stored as a 32-bit handle.
        assert!(!set.contains(widget_id));
        assert!(!set.contains(ptr_widget_id));
    }

    #[test]
    fn transparent_wrapper_and_array_propagate_both_ways() {
        let mut table = TypeTable::default();
        let u32_id = TypeId(1);
        let string_id = TypeId(2);
        let maybe_uninit_string_id = TypeId(3);
        let arr_maybe_uninit_id = TypeId(4);

        table.insert(u32_id, scalar(32, false));
        table.insert(string_id, struct_of(vec![("len", u32_id, 0)], 12, None));
        table.insert(
            maybe_uninit_string_id,
            TypeInfo {
                size: 12,
                align: 4,
                is_sized: true,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Union {
                    fields: vec![FieldLayout {
                        name: "value".to_owned(),
                        ty: string_id,
                        offset: 0,
                    }],
                    transparent_field: Some(0),
                },
            },
        );
        table.insert(
            arr_maybe_uninit_id,
            TypeInfo {
                size: 48,
                align: 4,
                is_sized: true,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Array { elem: maybe_uninit_string_id, len: 4 },
            },
        );

        // Seeding `MaybeUninit<String>` promotes `String` AND `[MaybeUninit<String>; 4]`.
        let set = classify_program(&table, &[ByteSeed::PtrCast { from: u32_id, to: maybe_uninit_string_id }]);
        assert!(set.contains(maybe_uninit_string_id));
        assert!(set.contains(string_id));
        assert!(set.contains(arr_maybe_uninit_id));
    }

    #[test]
    fn empty_seeds_keep_program_pure_object_model() {
        let mut table = TypeTable::default();
        let u32_id = TypeId(1);
        table.insert(u32_id, scalar(32, false));
        let set = classify_program(&table, &[]);
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);
    }
}
