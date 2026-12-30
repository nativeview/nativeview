//! The types of nested statics.
//!
//! `static mut BUF: &mut [u8; 3] = &mut [1, 2, 3]` is two statics. What the reference points at can be
//! written to, so there has to be one of it in the program, and rustc makes a static out of it. That
//! one has no type, other than what the pointers to it say.

use rustc_abi::{FieldsShape, Size};
use rustc_data_structures::fx::FxHashSet;
use rustc_hir::def::DefKind;
use rustc_hir::def_id::DefId;
use rustc_middle::mir::interpret::{Allocation, GlobalAlloc};
use rustc_middle::ty::layout::{HasTyCtxt, LayoutCx, TyAndLayout};
use rustc_middle::ty::{self, Ty, TyCtxt};

use super::raw;
use crate::value::typing_env;

fn is_nested(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
    matches!(tcx.def_kind(def_id), DefKind::Static { nested: true, .. })
}

/// The type of the static `def_id`.
pub(crate) fn static_type<'tcx>(tcx: TyCtxt<'tcx>, def_id: DefId) -> Ty<'tcx> {
    if is_nested(tcx, def_id) {
        return nested_type(tcx, def_id);
    }
    tcx.normalize_erasing_regions(typing_env(), tcx.type_of(def_id).instantiate_identity())
}

/// The type of `nested`: that of the pointer to the start of it, somewhere in the static it was
/// written in. Bytes, if there is none.
fn nested_type<'tcx>(tcx: TyCtxt<'tcx>, nested: DefId) -> Ty<'tcx> {
    let cx = LayoutCx::new(tcx, typing_env());
    let around = tcx.parent(nested);
    let mut seen = FxHashSet::default();
    let mut todo = Vec::new();
    todo.extend(tcx.eval_static_initializer(around).map(|alloc| (alloc, static_type(tcx, around))));
    while let Some((alloc, ty)) = todo.pop() {
        let alloc = alloc.inner();
        let Ok(layout) = tcx.layout_of(typing_env().as_query_input(ty)) else { continue };
        for &(at, prov) in alloc.provenance().ptrs().iter() {
            let pointee = pointer_at(&cx, alloc, layout, Size::ZERO, at)
                .and_then(|pointer| pointee(tcx, alloc, at, pointer));
            let Some(pointee) = pointee else { continue };
            if !seen.insert(prov.alloc_id()) {
                continue;
            }
            match tcx.global_alloc(prov.alloc_id()) {
                GlobalAlloc::Static(def_id) if def_id == nested => return pointee,
                GlobalAlloc::Static(def_id) if is_nested(tcx, def_id) => {
                    todo.extend(tcx.eval_static_initializer(def_id).map(|alloc| (alloc, pointee)));
                }
                GlobalAlloc::Memory(alloc) => todo.push((alloc, pointee)),
                _ => {}
            }
        }
    }
    let size = tcx.eval_static_initializer(nested).map_or(0, |alloc| alloc.inner().len());
    Ty::new_array(tcx, tcx.types.u8, size as u64)
}

/// The type of the pointer at byte `at` of `alloc`, in the value at `start` whose type `layout` has.
fn pointer_at<'tcx>(
    cx: &LayoutCx<'tcx>,
    alloc: &Allocation,
    layout: TyAndLayout<'tcx>,
    start: Size,
    at: Size,
) -> Option<Ty<'tcx>> {
    let layout = match layout.ty.kind() {
        ty::Ref(..) | ty::RawPtr(..) => return (start == at).then_some(layout.ty),
        ty::Adt(def, _) if def.is_enum() => {
            let variant = raw::variant_index(cx.tcx(), alloc, start, layout, def).ok()?;
            layout.for_variant(cx, variant)
        }
        _ => layout,
    };
    let field = |index: usize| {
        let (field, start) = (layout.field(cx, index), start + layout.fields.offset(index));
        let is_inside = start <= at && at < start + field.size;
        is_inside.then(|| pointer_at(cx, alloc, field, start, at)).flatten()
    };
    match layout.fields {
        FieldsShape::Array { stride, count } => {
            let index = (at - start).bytes().checked_div(stride.bytes())?;
            if index < count { field(index as usize) } else { None }
        }
        _ => (0..layout.fields.count()).find_map(field),
    }
}

/// The type of everything that the `pointer` at byte `at` of `alloc` points to, if that starts where
/// the pointer does.
fn pointee<'tcx>(
    tcx: TyCtxt<'tcx>,
    alloc: &Allocation,
    at: Size,
    pointer: Ty<'tcx>,
) -> Option<Ty<'tcx>> {
    let pointee = pointer.builtin_deref(true)?;
    let pointer = raw::read_pointer(tcx, alloc, at, raw::is_wide_pointee(pointee));
    if pointer.offset != Size::ZERO {
        return None;
    }
    match pointee.kind() {
        ty::Slice(elem) => Some(Ty::new_array(tcx, elem, pointer.meta?)),
        ty::Str => Some(Ty::new_array(tcx, tcx.types.u8, pointer.meta?)),
        ty::Dynamic(..) => Some(raw::trait_object(tcx, alloc, at)?.0),
        _ => Some(pointee),
    }
}
