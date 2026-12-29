//! Tail-reshaping and `#[repr(C)]` / wrapper field reprojection rows of `ptr::cast_pointer`.

use super::super::*;
use super::{CAST_DEPTH, sequenced};

/// The row of [`super::cast_pointer`] that reshapes a heap block into a **header plus an unsized tail**.
///
/// `Rc<[T]>` and `Arc<[T]>` are the whole of it: `allocate_for_slice` allocates a byte granular
/// block, casts it to the element type, rebuilds it as a `*mut [T]` of the tail's length and then
/// casts *that* to a `*mut RcInner<[T]>`. So the length arrives on the source record and nowhere
/// else -- a thin source has no metadata at all, and there is nothing to reshape by.
///
/// `__rt.retype_rc` does the reshape and returns the `{ ptr, meta }` a pointer to such a struct is;
/// `runtime/shim.js` documents the block layout and the two arrival states it accepts.
pub(super) fn reshape_to_tail<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from: Ty<'tcx>,
    to: Ty<'tcx>,
    tail: Ty<'tcx>,
    to_pointee: Ty<'tcx>,
    value: Expr,
) -> Expr {
    let element_size = match tail.kind() {
        ty::Slice(element) => size_of(fx.tcx, element),
        ty::Str => Some(1),
        _ => {
            return fx.zombie(format!(
                "rustc_codegen_js cannot build a pointer to `{to_pointee}`: only a slice or `str` \
                 tail is supported, and a `{tail}` tail is not"
            ));
        }
    };
    let Some(element_size) = element_size else {
        return fx.zombie(format!("the elements of `{tail}` have no size here"));
    };
    if !matches!(from.kind(), ty::Slice(_) | ty::Str) {
        return fx.zombie(format!(
            "rustc_codegen_js cannot cast a pointer to `{from}` into a pointer to `{to_pointee}`: \
             the length of the tail is not carried by the source pointer"
        ));
    }
    let (setup, pointer) = reread(fx, value, &[BUF, OFF, LEN]);
    let reshaped = jsast::rt_call(
        "retype_rc",
        vec![
            pointer.clone(),
            crate::alloc_support::header_factory(fx.cgu, to),
            jsast::num(element_size as f64),
            slot_len(pointer),
        ],
    );
    sequenced(setup, reshaped)
}

/// The reprojection row of [`super::cast_pointer`]: a pointer to a wrapper or `#[repr(C)]` struct,
/// cast to a pointer to its single non-ZST field, its offset-0 prefix field, or a `#[repr(C)]`
/// struct whose fields form an exact name/offset/type prefix of the source struct.
///
/// The chain is walked to see whether `to` is reached before anything is emitted, so a cast whose
/// target the chain never reaches falls through to the size rows rather than ending up pointing at
/// a field of the wrong type. Each step is `{ buf: p.buf[p.off], off: "<field>" }`.
pub(super) fn reproject_to_field<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from: Ty<'tcx>,
    to: Ty<'tcx>,
    value: &Expr,
    depth: u32,
) -> Option<Expr> {
    let tcx = fx.tcx;
    let mut chain = Vec::new();
    let mut current = from;
    for _ in depth..CAST_DEPTH {
        if is_repr_c_prefix_struct(tcx, current, to) {
            return Some(apply_reproject_chain(value.clone(), chain));
        }
        let (field_ty, key) = crate::intrinsics::sole_field(fx, current)
            .or_else(|| first_repr_c_field(fx, current))?;
        chain.push(key);
        current = peel_pattern(peel_transparent(tcx, field_ty));
        if current == to {
            return Some(apply_reproject_chain(value.clone(), chain));
        }
    }
    None
}

fn apply_reproject_chain(mut pointer: Expr, chain: Vec<crate::value::FieldKey>) -> Expr {
    for key in chain {
        pointer = match key {
            crate::value::FieldKey::Name(name) => slot(slot_element(pointer), jsast::string(name)),
            crate::value::FieldKey::Index(index) => {
                slot(slot_element(pointer), jsast::num(index as f64))
            }
            crate::value::FieldKey::Transparent => pointer,
        };
    }
    pointer
}

/// First non-ZST field at byte offset 0 of a `#[repr(C)]` struct (for C-style prefix-field casts
/// such as `*mut ReprCOpsAndCtx<T> -> *mut T` or `*const RustServiceOps -> *const DirectOpsHeader`).
fn first_repr_c_field<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    ty: Ty<'tcx>,
) -> Option<(Ty<'tcx>, crate::value::FieldKey)> {
    let tcx = fx.tcx;
    let ty::Adt(def, args) = ty.kind() else { return None };
    if !def.is_struct() || !def.repr().c() {
        return None;
    }
    let layout = tcx.layout_of(typing_env().as_query_input(ty)).ok()?;
    let variant = def.non_enum_variant();
    for (idx, field) in variant.fields.iter_enumerated() {
        let field_ty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
        if is_zst(tcx, field_ty) {
            continue;
        }
        if layout.fields.offset(idx.as_usize()) == rustc_abi::Size::ZERO {
            return Some((
                field_ty,
                crate::value::FieldKey::Name(crate::naming::Namer::field_name(variant, idx)),
            ));
        }
        return None;
    }
    None
}

/// Whether `from` and `to` are `#[repr(C)]` structs where every non-ZST field of `to` appears at
/// the same field index, JS property name, byte offset, and peeled representation type in `from`
/// (e.g. `*const NvMod<Name>HostOps -> *const DirectOpsHeader`).
fn is_repr_c_prefix_struct<'tcx>(tcx: TyCtxt<'tcx>, from: Ty<'tcx>, to: Ty<'tcx>) -> bool {
    let (ty::Adt(from_def, from_args), ty::Adt(to_def, to_args)) = (from.kind(), to.kind()) else {
        return false;
    };
    if !from_def.is_struct() || !to_def.is_struct() || !from_def.repr().c() || !to_def.repr().c() {
        return false;
    }
    let (Ok(from_layout), Ok(to_layout)) = (
        tcx.layout_of(typing_env().as_query_input(from)),
        tcx.layout_of(typing_env().as_query_input(to)),
    ) else {
        return false;
    };
    if !from_layout.is_sized() || !to_layout.is_sized() || from_layout.size < to_layout.size {
        return false;
    }
    let from_variant = from_def.non_enum_variant();
    let to_variant = to_def.non_enum_variant();
    if from_variant.fields.len() < to_variant.fields.len() {
        return false;
    }
    for (idx, to_field) in to_variant.fields.iter_enumerated() {
        let to_ty = tcx.normalize_erasing_regions(typing_env(), to_field.ty(tcx, to_args));
        if is_zst(tcx, to_ty) {
            continue;
        }
        let Some(from_field) = from_variant.fields.get(idx) else { return false };
        if crate::naming::Namer::field_name(from_variant, idx)
            != crate::naming::Namer::field_name(to_variant, idx)
        {
            return false;
        }
        if from_layout.fields.offset(idx.as_usize()) != to_layout.fields.offset(idx.as_usize()) {
            return false;
        }
        let from_ty = tcx.normalize_erasing_regions(typing_env(), from_field.ty(tcx, from_args));
        if peel_pattern(peel_transparent(tcx, from_ty))
            != peel_pattern(peel_transparent(tcx, to_ty))
        {
            return false;
        }
    }
    true
}
