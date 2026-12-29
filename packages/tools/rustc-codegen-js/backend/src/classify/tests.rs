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
