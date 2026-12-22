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
//!    `TypeKind::Scalar`, `EnumJsRepr::Number`, and fieldless / all-ZST-field `EnumJsRepr::Tag`).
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
        if let Some(parents) = inline_parents.get(&id) {
            for &parent in parents {
                enqueue(parent, &mut set, &mut queue);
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
mod tests {
    use super::*;
    use crate::ir::types::{EnumByteLayout, EnumJsRepr, FieldLayout, ScalarKind, VariantLayout};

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
        assert!(!set.contains(u32_id));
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

        let set =
            classify_program(&table, &[ByteSeed::PtrCast { from: u32_id, to: maybe_uninit_string_id }]);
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

    #[test]
    fn bare_scalars_and_transparent_scalar_wrappers_do_not_enter_byteset() {
        let mut table = TypeTable::default();
        let u8_id = TypeId(1);
        let usize_id = TypeId(2);
        let atomic_usize_id = TypeId(3);
        let slice_u8_id = TypeId(4);
        let arc_a_id = TypeId(5);
        let arc_b_id = TypeId(6);

        table.insert(u8_id, scalar(8, false));
        table.insert(usize_id, scalar(32, false));
        table.insert(atomic_usize_id, struct_of(vec![("v", usize_id, 0)], 4, Some(0)));
        table.insert(
            slice_u8_id,
            TypeInfo {
                size: 0,
                align: 1,
                is_sized: false,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Slice(u8_id),
            },
        );
        table.insert(arc_a_id, struct_of(vec![("strong", atomic_usize_id, 0)], 4, None));
        table.insert(arc_b_id, struct_of(vec![("strong", atomic_usize_id, 0)], 4, None));

        let set = classify_program(&table, &[ByteSeed::PtrCast { from: u8_id, to: arc_a_id }]);
        assert!(set.contains(arc_a_id));
        assert!(!set.contains(u8_id));
        assert!(!set.contains(slice_u8_id));
        assert!(!set.contains(atomic_usize_id));
        assert!(!set.contains(arc_b_id));
    }

    #[test]
    fn fieldless_and_zst_field_enums_act_as_byteset_boundaries() {
        let mut table = TypeTable::default();
        let zst_id = TypeId(1);
        let u32_id = TypeId(2);
        let fieldless_id = TypeId(3);
        let res_unit_id = TypeId(4);
        let seed_parent_id = TypeId(5);
        let sibling_parent_id = TypeId(6);

        table.insert(
            zst_id,
            TypeInfo {
                size: 0,
                align: 1,
                is_sized: true,
                is_zst: true,
                is_indirect_js: false,
                kind: TypeKind::Zst,
            },
        );
        table.insert(u32_id, scalar(32, false));
        table.insert(
            fieldless_id,
            TypeInfo {
                size: 1,
                align: 1,
                is_sized: true,
                is_zst: false,
                is_indirect_js: false,
                kind: TypeKind::Enum {
                    js_repr: EnumJsRepr::Tag { fieldless: true },
                    byte_layout: EnumByteLayout::Direct {
                        tag_offset: 0,
                        tag_size: 1,
                        tag_signed: false,
                        discriminants: vec![(0, 0), (1, 1)],
                    },
                    variants: vec![
                        VariantLayout { name: "Disposed".to_owned(), fields: vec![] },
                        VariantLayout { name: "WrongRuntime".to_owned(), fields: vec![] },
                    ],
                },
            },
        );
        table.insert(
            res_unit_id,
            TypeInfo {
                size: 1,
                align: 1,
                is_sized: true,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Enum {
                    js_repr: EnumJsRepr::Tag { fieldless: false },
                    byte_layout: EnumByteLayout::Direct {
                        tag_offset: 0,
                        tag_size: 1,
                        tag_signed: false,
                        discriminants: vec![(0, 0), (1, 1)],
                    },
                    variants: vec![
                        VariantLayout {
                            name: "Ok".to_owned(),
                            fields: vec![FieldLayout { name: "_0".to_owned(), ty: zst_id, offset: 0 }],
                        },
                        VariantLayout {
                            name: "Err".to_owned(),
                            fields: vec![FieldLayout { name: "_0".to_owned(), ty: zst_id, offset: 0 }],
                        },
                    ],
                },
            },
        );
        table.insert(
            seed_parent_id,
            struct_of(vec![("e", fieldless_id, 0), ("r", res_unit_id, 1), ("x", u32_id, 4)], 8, None),
        );
        table.insert(
            sibling_parent_id,
            struct_of(vec![("e", fieldless_id, 0), ("r", res_unit_id, 1)], 2, None),
        );

        let set = classify_program(&table, &[ByteSeed::ByteIntrinsic { ty: seed_parent_id }]);
        assert!(set.contains(seed_parent_id));
        assert!(!set.contains(fieldless_id));
        assert!(!set.contains(res_unit_id));
        assert!(!set.contains(sibling_parent_id));
    }

    #[test]
    fn niche_1byte_scalar_and_fieldless_payload_enums_act_as_byteset_boundaries() {
        let mut table = TypeTable::default();
        let zst_id = TypeId(1);
        let bool_id = TypeId(2);
        let err_id = TypeId(3);
        let res_err_id = TypeId(4);
        let opt_bool_id = TypeId(5);
        let seed_parent_id = TypeId(6);
        let sibling_parent_id = TypeId(7);

        table.insert(
            zst_id,
            TypeInfo {
                size: 0,
                align: 1,
                is_sized: true,
                is_zst: true,
                is_indirect_js: false,
                kind: TypeKind::Zst,
            },
        );
        table.insert(
            bool_id,
            TypeInfo {
                size: 1,
                align: 1,
                is_sized: true,
                is_zst: false,
                is_indirect_js: false,
                kind: TypeKind::Scalar(ScalarKind::Bool),
            },
        );
        table.insert(
            err_id,
            TypeInfo {
                size: 1,
                align: 1,
                is_sized: true,
                is_zst: false,
                is_indirect_js: false,
                kind: TypeKind::Enum {
                    js_repr: EnumJsRepr::Tag { fieldless: true },
                    byte_layout: EnumByteLayout::Direct {
                        tag_offset: 0,
                        tag_size: 1,
                        tag_signed: false,
                        discriminants: vec![(0, 0), (1, 1)],
                    },
                    variants: vec![
                        VariantLayout { name: "Disposed".to_owned(), fields: vec![] },
                        VariantLayout { name: "WrongRuntime".to_owned(), fields: vec![] },
                    ],
                },
            },
        );
        table.insert(
            res_err_id,
            TypeInfo {
                size: 1,
                align: 1,
                is_sized: true,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Enum {
                    js_repr: EnumJsRepr::Tag { fieldless: false },
                    byte_layout: EnumByteLayout::Niche {
                        tag_offset: 0,
                        tag_size: 1,
                        untagged_variant: 1,
                        niche_start: 0,
                        niche_end: 0,
                        niche_value_start: 2,
                    },
                    variants: vec![
                        VariantLayout {
                            name: "Ok".to_owned(),
                            fields: vec![FieldLayout { name: "_0".to_owned(), ty: zst_id, offset: 0 }],
                        },
                        VariantLayout {
                            name: "Err".to_owned(),
                            fields: vec![FieldLayout { name: "_0".to_owned(), ty: err_id, offset: 0 }],
                        },
                    ],
                },
            },
        );
        table.insert(
            opt_bool_id,
            TypeInfo {
                size: 1,
                align: 1,
                is_sized: true,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Enum {
                    js_repr: EnumJsRepr::Tag { fieldless: false },
                    byte_layout: EnumByteLayout::Niche {
                        tag_offset: 0,
                        tag_size: 1,
                        untagged_variant: 1,
                        niche_start: 0,
                        niche_end: 0,
                        niche_value_start: 2,
                    },
                    variants: vec![
                        VariantLayout { name: "None".to_owned(), fields: vec![] },
                        VariantLayout {
                            name: "Some".to_owned(),
                            fields: vec![FieldLayout { name: "_0".to_owned(), ty: bool_id, offset: 0 }],
                        },
                    ],
                },
            },
        );
        table.insert(
            seed_parent_id,
            struct_of(vec![("r", res_err_id, 0), ("b", opt_bool_id, 1)], 2, None),
        );
        table.insert(
            sibling_parent_id,
            struct_of(vec![("r", res_err_id, 0), ("b", opt_bool_id, 1)], 2, None),
        );

        let set = classify_program(&table, &[ByteSeed::ByteIntrinsic { ty: seed_parent_id }]);
        assert!(set.contains(seed_parent_id));
        assert!(!set.contains(res_err_id));
        assert!(!set.contains(opt_bool_id));
        assert!(!set.contains(sibling_parent_id));
    }
}
