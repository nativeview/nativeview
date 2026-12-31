use std::collections::BTreeMap;

use super::*;
use crate::ir::testing::{Types, at, func, int};
use crate::ir::types::{FieldLayout, ScalarKind, TypeInfo};
use crate::ir::{TypeId, TypeKind};
use crate::item::Linkage;

fn build_witness_types() -> (TypeTable, TypeId, TypeId, TypeId, TypeId, TypeId) {
    let mut types = TypeTable::default();
    let unit = TypeId(1);
    types.insert(
        unit,
        TypeInfo {
            size: 0,
            align: 1,
            is_sized: true,
            is_zst: true,
            is_indirect_js: false,
            kind: TypeKind::Zst,
        },
    );
    let bool_ty = TypeId(2);
    types.insert(
        bool_ty,
        TypeInfo {
            size: 1,
            align: 1,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Bool),
        },
    );
    let witness_ty = TypeId(3);
    types.insert(
        witness_ty,
        TypeInfo {
            size: 1,
            align: 1,
            is_sized: true,
            is_zst: false,
            is_indirect_js: true,
            kind: TypeKind::Struct {
                fields: vec![FieldLayout { name: "0".into(), ty: bool_ty, offset: 0 }],
                transparent_field: Some(0),
                unsized_tail: None,
                is_rc_inner: false,
            },
        },
    );
    let ref_witness = TypeId(4);
    types.insert(
        ref_witness,
        TypeInfo {
            size: 4,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Ptr { pointee: witness_ty, is_raw: false, is_mut: false },
        },
    );
    let mut_bool_ptr = TypeId(5);
    types.insert(
        mut_bool_ptr,
        TypeInfo {
            size: 4,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Ptr { pointee: bool_ty, is_raw: true, is_mut: true },
        },
    );
    (types, unit, bool_ty, witness_ty, ref_witness, mut_bool_ptr)
}

fn make_item(name: &str, kind: ItemKind, ir: IrItem, refs: &[&str], linkage: Linkage) -> LinkItem {
    LinkItem { ir: Some(ir), ..LinkItem::for_test(name, kind, "", refs, linkage) }
}

fn local(name: &str, ty: TypeId) -> IrLocal {
    IrLocal { name: name.into(), ty, is_param: false, spread_arity: None, bare_borrowed: false, keeps_object: false }
}

#[test]
fn folds_write_never_witness_and_preserves_written_witness() {
    let (types, unit, bool_ty, witness_ty, ref_witness, mut_bool_ptr) = build_witness_types();
    let dead_static = JsName::new("DEAD_WITNESS$h1".into());
    let live_static = JsName::new("LIVE_WITNESS$h2".into());
    let dead_sub = JsName::new("dead_subsystem$h3".into());
    let live_sub = JsName::new("live_subsystem$h4".into());

    let entry_ir = IrFn {
        locals: vec![
            local("_0", unit),
            local("_1", ref_witness),
            local("_2", mut_bool_ptr),
            local("_3", bool_ty),
            local("_4", ref_witness),
            local("_5", mut_bool_ptr),
            local("_6", bool_ty),
        ],
        arg_count: 0,
        tracks_caller: false,
        blocks: vec![
            IrBlock {
                stmts: vec![
                    IrStmt::Assign {
                        place: IrPlace { local: 1, projections: vec![] },
                        rvalue: IrRvalue::Use(IrOperand::Const(IrConst::StaticRef {
                            name: dead_static.clone(),
                            ty: ref_witness,
                            of: witness_ty,
                        })),
                    },
                    IrStmt::Assign {
                        place: IrPlace { local: 2, projections: vec![] },
                        rvalue: IrRvalue::RawPtr {
                            place: IrPlace {
                                local: 1,
                                projections: vec![
                                    IrPlaceElem::Deref,
                                    IrPlaceElem::Field { index: 0, ty: bool_ty },
                                ],
                            },
                            is_mut: true,
                        },
                    },
                    IrStmt::Assign {
                        place: IrPlace { local: 3, projections: vec![] },
                        rvalue: IrRvalue::Use(IrOperand::Copy(IrPlace {
                            local: 2,
                            projections: vec![IrPlaceElem::Deref],
                        })),
                    },
                ],
                term: IrTerm::SwitchInt {
                    discr: IrOperand::Copy(IrPlace { local: 3, projections: vec![] }),
                    discr_ty: bool_ty,
                    targets: vec![(0, 2)],
                    otherwise: 1,
                },
            },
            IrBlock {
                stmts: vec![],
                term: IrTerm::Call {
                    callee: IrCallee::Direct(dead_sub.clone()),
                    is_rust_call: false,
                    args: vec![],
                    dest: IrPlace { local: 0, projections: vec![] },
                    target: Some(2),
                    caller_loc: None,
                },
            },
            IrBlock {
                stmts: vec![
                    IrStmt::Assign {
                        place: IrPlace { local: 4, projections: vec![] },
                        rvalue: IrRvalue::Use(IrOperand::Const(IrConst::StaticRef {
                            name: live_static.clone(),
                            ty: ref_witness,
                            of: witness_ty,
                        })),
                    },
                    IrStmt::Assign {
                        place: IrPlace { local: 5, projections: vec![] },
                        rvalue: IrRvalue::RawPtr {
                            place: IrPlace {
                                local: 4,
                                projections: vec![
                                    IrPlaceElem::Deref,
                                    IrPlaceElem::Field { index: 0, ty: bool_ty },
                                ],
                            },
                            is_mut: true,
                        },
                    },
                    IrStmt::Assign {
                        place: IrPlace { local: 5, projections: vec![IrPlaceElem::Deref] },
                        rvalue: IrRvalue::Use(IrOperand::Const(IrConst::Bool(true))),
                    },
                    IrStmt::Assign {
                        place: IrPlace { local: 6, projections: vec![] },
                        rvalue: IrRvalue::Use(IrOperand::Copy(IrPlace {
                            local: 5,
                            projections: vec![IrPlaceElem::Deref],
                        })),
                    },
                ],
                term: IrTerm::SwitchInt {
                    discr: IrOperand::Copy(IrPlace { local: 6, projections: vec![] }),
                    discr_ty: bool_ty,
                    targets: vec![(0, 4)],
                    otherwise: 3,
                },
            },
            IrBlock {
                stmts: vec![],
                term: IrTerm::Call {
                    callee: IrCallee::Direct(live_sub.clone()),
                    is_rust_call: false,
                    args: vec![],
                    dest: IrPlace { local: 0, projections: vec![] },
                    target: Some(4),
                    caller_loc: None,
                },
            },
            IrBlock { stmts: vec![], term: IrTerm::Return },
        ],
    };

    let empty_fn = IrFn {
        locals: vec![local("_0", unit)],
        arg_count: 0,
        tracks_caller: false,
        blocks: vec![IrBlock { stmts: vec![], term: IrTerm::Return }],
    };

    let mut table = BTreeMap::new();
    for item in [
        make_item(
            dead_static.as_str(),
            ItemKind::Static,
            IrItem::Static(IrStatic {
                ty: witness_ty,
                init: IrConst::RawAlloc { bytes: vec![0], unwritten: vec![], relocs: vec![], ty: witness_ty },
            }),
            &[],
            Linkage::internal(),
        ),
        make_item(
            live_static.as_str(),
            ItemKind::Static,
            IrItem::Static(IrStatic {
                ty: witness_ty,
                init: IrConst::RawAlloc { bytes: vec![0], unwritten: vec![], relocs: vec![], ty: witness_ty },
            }),
            &[],
            Linkage::internal(),
        ),
        make_item(
            dead_sub.as_str(),
            ItemKind::Fn,
            IrItem::Fn(empty_fn.clone()),
            &[],
            Linkage::internal(),
        ),
        make_item(live_sub.as_str(), ItemKind::Fn, IrItem::Fn(empty_fn), &[], Linkage::internal()),
        make_item(
            "entry",
            ItemKind::Fn,
            IrItem::Fn(entry_ir),
            &[dead_static.as_str(), live_static.as_str(), dead_sub.as_str(), live_sub.as_str()],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }

    let roots = vec![JsName::new("entry".into())];
    let (mut reachable, mut parents) = super::super::graph::reach_from(&table, &roots);
    let folded = fold_program(&mut table, &types, &mut reachable, &mut parents, |tbl, _, r, p| {
        let (r2, p2) = super::super::graph::reach_from(tbl, &roots);
        *r = r2;
        *p = p2;
    });

    assert!(folded.contains(&JsName::new("entry".into())));
    assert!(!reachable.contains(&dead_static), "DEAD_WITNESS should be pruned");
    assert!(!reachable.contains(&dead_sub), "dead_subsystem should be dead-stripped");
    assert!(reachable.contains(&live_static), "LIVE_WITNESS must remain reachable");
    assert!(reachable.contains(&live_sub), "live_subsystem must remain reachable");
}

#[test]
fn does_not_fold_escaped_witness_passed_to_unknown_fn() {
    let (types, unit, bool_ty, witness_ty, ref_witness, mut_bool_ptr) = build_witness_types();
    let esc_static = JsName::new("ESCAPED_WITNESS$h1".into());
    let helper = JsName::new("opaque_helper$h2".into());
    let sub = JsName::new("sub$h3".into());

    let entry_ir = IrFn {
        locals: vec![
            local("_0", unit),
            local("_1", ref_witness),
            local("_2", mut_bool_ptr),
            local("_3", bool_ty),
        ],
        arg_count: 0,
        tracks_caller: false,
        blocks: vec![
            IrBlock {
                stmts: vec![IrStmt::Assign {
                    place: IrPlace { local: 1, projections: vec![] },
                    rvalue: IrRvalue::Use(IrOperand::Const(IrConst::StaticRef {
                        name: esc_static.clone(),
                        ty: ref_witness,
                        of: witness_ty,
                    })),
                }],
                term: IrTerm::Call {
                    callee: IrCallee::Direct(helper.clone()),
                    is_rust_call: false,
                    args: vec![IrOperand::Copy(IrPlace { local: 1, projections: vec![] })],
                    dest: IrPlace { local: 0, projections: vec![] },
                    target: Some(1),
                    caller_loc: None,
                },
            },
            IrBlock {
                stmts: vec![
                    IrStmt::Assign {
                        place: IrPlace { local: 2, projections: vec![] },
                        rvalue: IrRvalue::RawPtr {
                            place: IrPlace {
                                local: 1,
                                projections: vec![
                                    IrPlaceElem::Deref,
                                    IrPlaceElem::Field { index: 0, ty: bool_ty },
                                ],
                            },
                            is_mut: true,
                        },
                    },
                    IrStmt::Assign {
                        place: IrPlace { local: 3, projections: vec![] },
                        rvalue: IrRvalue::Use(IrOperand::Copy(IrPlace {
                            local: 2,
                            projections: vec![IrPlaceElem::Deref],
                        })),
                    },
                ],
                term: IrTerm::SwitchInt {
                    discr: IrOperand::Copy(IrPlace { local: 3, projections: vec![] }),
                    discr_ty: bool_ty,
                    targets: vec![(0, 3)],
                    otherwise: 2,
                },
            },
            IrBlock {
                stmts: vec![],
                term: IrTerm::Call {
                    callee: IrCallee::Direct(sub.clone()),
                    is_rust_call: false,
                    args: vec![],
                    dest: IrPlace { local: 0, projections: vec![] },
                    target: Some(3),
                    caller_loc: None,
                },
            },
            IrBlock { stmts: vec![], term: IrTerm::Return },
        ],
    };

    let empty_fn = IrFn {
        locals: vec![local("_0", unit)],
        arg_count: 0,
        tracks_caller: false,
        blocks: vec![IrBlock { stmts: vec![], term: IrTerm::Return }],
    };

    let mut table = BTreeMap::new();
    for item in [
        make_item(
            esc_static.as_str(),
            ItemKind::Static,
            IrItem::Static(IrStatic {
                ty: witness_ty,
                init: IrConst::RawAlloc { bytes: vec![0], unwritten: vec![], relocs: vec![], ty: witness_ty },
            }),
            &[],
            Linkage::internal(),
        ),
        make_item(
            helper.as_str(),
            ItemKind::Fn,
            IrItem::Fn(IrFn {
                locals: vec![local("_0", unit), local("_1", ref_witness)],
                arg_count: 1,
                tracks_caller: false,
                blocks: vec![IrBlock { stmts: vec![], term: IrTerm::Return }],
            }),
            &[],
            Linkage::internal(),
        ),
        make_item(sub.as_str(), ItemKind::Fn, IrItem::Fn(empty_fn), &[], Linkage::internal()),
        make_item(
            "entry",
            ItemKind::Fn,
            IrItem::Fn(entry_ir),
            &[esc_static.as_str(), helper.as_str(), sub.as_str()],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }

    let roots = vec![JsName::new("entry".into())];
    let (mut reachable, mut parents) = super::super::graph::reach_from(&table, &roots);
    let _ = fold_program(&mut table, &types, &mut reachable, &mut parents, |tbl, _, r, p| {
        let (r2, p2) = super::super::graph::reach_from(tbl, &roots);
        *r = r2;
        *p = p2;
    });

    assert!(reachable.contains(&esc_static), "escaped static must not be folded");
    assert!(reachable.contains(&sub), "branch guarded by escaped static must stay live");
}

#[test]
fn single_bool_field_struct_constructor_is_not_folded_to_raw_bool() {
    let mut types = TypeTable::default();
    let unit_ty = TypeId(1);
    let bool_ty = TypeId(2);
    let struct_ty = TypeId(3);
    types.insert(
        unit_ty,
        TypeInfo {
            size: 0,
            align: 1,
            is_sized: true,
            is_zst: true,
            is_indirect_js: false,
            kind: TypeKind::Zst,
        },
    );
    types.insert(
        bool_ty,
        TypeInfo {
            size: 1,
            align: 1,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Bool),
        },
    );
    types.insert(
        struct_ty,
        TypeInfo {
            size: 1,
            align: 1,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Struct {
                fields: vec![FieldLayout { name: "flag".into(), ty: bool_ty, offset: 0 }],
                transparent_field: None,
                unsized_tail: None,
                is_rc_inner: false,
            },
        },
    );

    let ctor = JsName::new("make_flag".into());
    let ctor_fn = IrFn {
        locals: vec![local("_0", struct_ty)],
        arg_count: 0,
        tracks_caller: false,
        blocks: vec![IrBlock {
            stmts: vec![IrStmt::Assign {
                place: IrPlace { local: 0, projections: vec![] },
                rvalue: IrRvalue::Aggregate {
                    kind: IrAggregateKind::Struct,
                    operands: vec![IrOperand::Const(IrConst::Bool(false))],
                    ty: struct_ty,
                },
            }],
            term: IrTerm::Return,
        }],
    };
    let entry_fn = IrFn {
        locals: vec![local("_0", unit_ty), local("_1", struct_ty)],
        arg_count: 0,
        tracks_caller: false,
        blocks: vec![
            IrBlock {
                stmts: vec![],
                term: IrTerm::Call {
                    callee: IrCallee::Direct(ctor.clone()),
                    is_rust_call: false,
                    args: vec![],
                    dest: IrPlace { local: 1, projections: vec![] },
                    target: Some(1),
                    caller_loc: None,
                },
            },
            IrBlock { stmts: vec![], term: IrTerm::Return },
        ],
    };

    let mut table = BTreeMap::new();
    table.insert(
        ctor.clone(),
        make_item(ctor.as_str(), ItemKind::Fn, IrItem::Fn(ctor_fn), &[], Linkage::internal()),
    );
    table.insert(
        JsName::new("entry".into()),
        make_item(
            "entry",
            ItemKind::Fn,
            IrItem::Fn(entry_fn),
            &[ctor.as_str()],
            Linkage::exported("entry".into()),
        ),
    );

    let roots = vec![JsName::new("entry".into())];
    let (mut reachable, mut parents) = super::super::graph::reach_from(&table, &roots);
    let _ = fold_program(&mut table, &types, &mut reachable, &mut parents, |tbl, _, r, p| {
        let (r2, p2) = super::super::graph::reach_from(tbl, &roots);
        *r = r2;
        *p = p2;
    });

    assert!(
        reachable.contains(&ctor),
        "0-arg constructor returning a non-transparent 1-field bool struct must NOT be folded to raw IrConst::Bool"
    );
}

/// The body of an intrinsic is called like any other function, if the intrinsic has no lowering.
#[test]
fn the_body_of_an_intrinsic_is_a_callee() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let [entry, body] = ["entry", "body"].map(|name| JsName::new(name.to_owned()));
    let call = |callee, value| IrBlock {
        stmts: vec![],
        term: IrTerm::Call {
            callee,
            is_rust_call: false,
            args: vec![int(32, value)],
            dest: at(0, &[]),
            target: Some(1),
            caller_loc: None,
        },
    };
    let fallback = |name: &JsName| IrCallee::Intrinsic {
        name: "new_in_core".to_owned(),
        type_args: vec![],
        body: Some(name.clone()),
    };
    let states = |other: IrCallee| {
        let mut caller = func(word, &[], &[], vec![]);
        caller.blocks = vec![call(IrCallee::Direct(body.clone()), 5), call(other, 7)];
        let IrTerm::Call { target, .. } = &mut caller.blocks[1].term else { unreachable!() };
        *target = None;
        let refs = collect_ir_fn_refs(&caller, &entry, false);
        let callee = func(word, &[("a", word)], &[], vec![]);
        let root = Linkage { root: true, ..Linkage::internal() };
        let items = [
            make_item("entry", ItemKind::Fn, IrItem::Fn(caller), &["body"], root),
            make_item("body", ItemKind::Fn, IrItem::Fn(callee), &[], Linkage::internal()),
        ];
        let table = items.into_iter().map(|item| (item.name.clone(), item)).collect();
        let names = [entry.clone(), body.clone()];
        (refs, interproc::find_const_params(&table, &t.table, &names).remove(&body))
    };
    let (refs, params) = states(fallback(&body));
    assert_eq!(refs, BTreeSet::from([body.clone()]));
    let passed = |vals| Some(vec![Lattice::Known(ConstVal::IntSet { bits: 32, signed: false, vals })]);
    assert_eq!(params, passed(vec![5, 7]));
    let (_, params) = states(IrCallee::Direct(entry.clone()));
    assert_ne!(params, passed(vec![5, 7]));
}
