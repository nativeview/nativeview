//! Fat `dyn Trait` pointer <-> two-word integer aggregate transmute helpers, plus same-size
//! `core::mem::transmute_copy` detection.

use rustc_hir::def_id::DefId;

use super::*;

/// If `def_id` is `core::mem::transmute_copy::<Src, Dst>` with sized `Src` and
/// `size_of::<Src>() == size_of::<Dst>()`, returns `Some((src_ty, dst_ty))` so callers can lower
/// it directly through [`codegen_transmute`] without emitting a `PtrCast` `ByteSeed`.
pub(crate) fn is_same_size_transmute_copy<'tcx>(
    tcx: TyCtxt<'tcx>,
    def_id: DefId,
    generic_args: ty::GenericArgs<'tcx>,
) -> Option<(Ty<'tcx>, Ty<'tcx>)> {
    if tcx.item_name(def_id).as_str() != "transmute_copy"
        || tcx.crate_name(def_id.krate).as_str() != "core"
    {
        return None;
    }
    let src_ty = generic_args.type_at(0);
    let dst_ty = generic_args.type_at(1);
    let src_size = ptr::size_of(tcx, src_ty)?;
    let dst_size = ptr::size_of(tcx, dst_ty)?;
    (src_size == dst_size).then_some((src_ty, dst_ty))
}

/// Whether `ty` is a fat pointer (`&dyn Trait`, `&mut dyn Trait`, `*const dyn Trait`, `*mut dyn Trait`).
pub(super) fn is_dyn_fat_ptr<'tcx>(ty: Ty<'tcx>) -> bool {
    matches!(value::peel_pattern(ty).builtin_deref(true).map(Ty::kind), Some(ty::Dynamic(..)))
}

/// Transmutes a two-word pointer-sized integer pair (`(usize, usize)`, `[usize; 2]`, or 2-word
/// struct) into a fat `dyn Trait` pointer via `__rt.from_handle`.
pub(super) fn transmute_pair_to_dyn<'tcx>(
    tcx: TyCtxt<'tcx>,
    from_ty: Ty<'tcx>,
    value: Expr,
) -> Option<Expr> {
    let pair = two_word_int_aggregate(tcx, from_ty)?;
    let p = jsast::id(super::transmute::BYTES_PARAM);
    let data = jsast::rt_call("from_handle", vec![pair.read(p.clone(), 0)]);
    let meta = jsast::rt_call("from_handle", vec![pair.read(p, 1)]);
    Some(jsast::call(
        jsast::arrow(
            vec![super::transmute::BYTES_PARAM.to_string()],
            crate::ptr::fat_dyn(data, meta),
        ),
        vec![value],
    ))
}

/// Transmutes a fat `dyn Trait` pointer into a two-word pointer-sized integer aggregate via
/// `__rt.handle_of`, matching `lin_store_fat` / `lin_load_fat` so Object and hybrid halves stay
/// interoperable.
pub(super) fn transmute_dyn_to_pair<'tcx>(
    tcx: TyCtxt<'tcx>,
    to_ty: Ty<'tcx>,
    value: Expr,
) -> Option<Expr> {
    let pair = two_word_int_aggregate(tcx, to_ty)?;
    let p = jsast::id(super::transmute::BYTES_PARAM);
    let w0 = mask(
        pair.ints[0].repr,
        pair.ints[0].signed,
        pair.ints[0].bits,
        jsast::rt_call("handle_of", vec![jsast::member(p.clone(), crate::ptr::PTR)]),
    );
    let w1 = mask(
        pair.ints[1].repr,
        pair.ints[1].signed,
        pair.ints[1].bits,
        jsast::rt_call("handle_of", vec![jsast::member(p, crate::ptr::META)]),
    );
    Some(jsast::call(
        jsast::arrow(vec![super::transmute::BYTES_PARAM.to_string()], pair.build(w0, w1)),
        vec![value],
    ))
}

struct TwoWordPair {
    ints: [Int; 2],
    keys: Option<[String; 2]>,
}

impl TwoWordPair {
    fn read(&self, base: Expr, idx: usize) -> Expr {
        match &self.keys {
            Some(keys) => jsast::member(base, keys[idx].clone()),
            None => jsast::index(base, jsast::num(idx as f64)),
        }
    }

    fn build(&self, w0: Expr, w1: Expr) -> Expr {
        match &self.keys {
            Some(keys) => jsast::object(vec![(keys[0].clone(), w0), (keys[1].clone(), w1)]),
            None => jsast::array(vec![w0, w1]),
        }
    }
}

fn two_word_int_aggregate<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<TwoWordPair> {
    let ptr_bits = super::transmute::pointer_bits(tcx);
    let word_int = |t: Ty<'tcx>| -> Option<Int> {
        let t = value::peel_pattern(value::peel_transparent(tcx, t));
        let (signed, bits) = int_info(tcx, t)?;
        (bits == ptr_bits).then(|| Int { repr: int_repr(t), signed, bits })
    };
    match value::peel_pattern(ty).kind() {
        ty::Tuple(elems) => {
            let live: Vec<(usize, Ty<'tcx>)> =
                elems.iter().enumerate().filter(|(_, t)| !is_zst(tcx, *t)).collect();
            if live.len() == 2 && live[0].0 == 0 && live[1].0 == 1 {
                return Some(TwoWordPair {
                    ints: [word_int(live[0].1)?, word_int(live[1].1)?],
                    keys: None,
                });
            }
            None
        }
        ty::Array(elem, count) if count.try_to_target_usize(tcx) == Some(2) => {
            let int = word_int(elem)?;
            Some(TwoWordPair { ints: [int, int], keys: None })
        }
        ty::Adt(def, args) if def.is_struct() => {
            let variant = def.non_enum_variant();
            let live: Vec<_> = variant
                .fields
                .iter_enumerated()
                .filter_map(|(i, f)| {
                    let ft = tcx.normalize_erasing_regions(typing_env(), f.ty(tcx, args));
                    (!is_zst(tcx, ft)).then(|| (Namer::field_name(variant, i), ft))
                })
                .collect();
            if live.len() == 2 {
                return Some(TwoWordPair {
                    ints: [word_int(live[0].1)?, word_int(live[1].1)?],
                    keys: Some([live[0].0.clone(), live[1].0.clone()]),
                });
            }
            None
        }
        _ => None,
    }
}
