//! Diagnose type erasure while the application expression still has a rustc span.
//! By link time a PtrCast seed only contains two type ids, and the hybrid lowering
//! can replace the original cast (including any ordinary lowering error).

use super::*;
use rustc_hir::def_id::DefId;
use rustc_middle::mir::{self, BinOp, Operand, Place, Rvalue, StatementKind, TerminatorKind};
use rustc_middle::ty::Instance;
use rustc_span::{Span, Spanned};
use std::collections::HashSet;

/// Follow inline fields only, as in ByteSet propagation. A raw pointer, reference or
/// boxed pointer is a handle and does not inline the value it points at.
fn resident<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
    visited: &mut HashSet<Ty<'tcx>>,
) -> Option<Ty<'tcx>> {
    let ty = peel_pattern(ty);
    if !visited.insert(ty) || is_zst(tcx, ty) {
        return None;
    }
    match ty.kind() {
        ty::Adt(def, args) if !def.is_box() => {
            if is_js_resident_adt(tcx, def.did()) {
                return Some(ty);
            }
            def.all_fields().find_map(|field| {
                let field_ty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
                resident(tcx, field_ty, visited)
            })
        }
        ty::Tuple(fields) => fields
            .iter()
            .find_map(|field| resident(tcx, field, visited)),
        ty::Array(elem, _) | ty::Slice(elem) => resident(tcx, elem, visited),
        ty::Closure(_, args) => args
            .as_closure()
            .upvar_tys()
            .iter()
            .find_map(|upvar| resident(tcx, upvar, visited)),
        ty::Coroutine(_, args) => args
            .as_coroutine()
            .upvar_tys()
            .iter()
            .find_map(|upvar| resident(tcx, upvar, visited)),
        ty::CoroutineClosure(_, args) => args
            .as_coroutine_closure()
            .upvar_tys()
            .iter()
            .find_map(|upvar| resident(tcx, upvar, visited)),
        _ => None,
    }
}

fn is_js_resident_adt(tcx: TyCtxt<'_>, did: rustc_hir::def_id::DefId) -> bool {
    if tcx.lang_items().string() == Some(did) {
        return true;
    }
    if tcx.get_diagnostic_name(did).is_some_and(|name| {
        matches!(
            name.as_str(),
            "Rc" | "Arc"
                | "RcWeak"
                | "ArcWeak"
                | "Vec"
                | "VecDeque"
                | "HashMap"
                | "HashSet"
                | "BTreeMap"
                | "BTreeSet"
        )
    }) {
        return true;
    }
    let item_name = tcx.opt_item_name(did);
    matches!(
        (tcx.crate_name(did.krate).as_str(), item_name.as_ref().map(|s| s.as_str())),
        ("alloc", Some("Weak" | "VecDeque" | "BTreeMap" | "BTreeSet" | "RawVec" | "RawVecInner"))
            | ("nativeview_js_host", Some("HashMap" | "HashSet"))
    )
}

fn word<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    matches!(
        peel_pattern(peel_transparent(tcx, ty)).kind(),
        ty::Int(_) | ty::Uint(_)
    )
}

fn is_byte_like<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    peel_pattern(peel_transparent(tcx, ty)) == tcx.types.u8
}

fn is_byte_slice<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    matches!(
        peel_pattern(peel_transparent(tcx, ty)).kind(),
        ty::Slice(elem) if is_byte_like(tcx, elem)
    )
}

fn is_non_byte_word<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    !is_byte_like(tcx, ty) && word(tcx, ty)
}

fn words<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    matches!(
        peel_pattern(peel_transparent(tcx, ty)).kind(),
        ty::Array(elem, _) | ty::Slice(elem) if word(tcx, elem)
    )
}

/// Concrete inline word storage that unambiguously identifies a stack/inline buffer (arrays of
/// words/bytes, aligned wrapper structs over them, or non-byte word slices), excluding bare `u8`,
/// `MaybeUninit<u8>`, and unsized `[u8]` / `[MaybeUninit<u8>]` slices which allocators return.
fn is_concrete_word_storage<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    !is_byte_slice(tcx, ty) && is_word_storage(tcx, ty)
}

/// Matches raw word/byte buffers including aligned wrapper structs whose sole non-ZST payload
/// is an array or slice of words (e.g. `#[repr(C, align(8))] struct Buf([MaybeUninit<u8>; 64])`).
fn is_word_storage<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    if words(tcx, ty) {
        return true;
    }
    let peeled = peel_pattern(peel_transparent(tcx, ty));
    let ty::Adt(def, args) = peeled.kind() else {
        return false;
    };
    if !def.is_struct() && !def.is_union() {
        return false;
    }
    let variant = def.non_enum_variant();
    let mut live = variant.fields.iter().filter_map(|field| {
        let field_ty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
        (!is_zst(tcx, field_ty)).then_some(field_ty)
    });
    let Some(sole) = live.next() else {
        return false;
    };
    live.next().is_none() && words(tcx, sole)
}

/// Extracts the pointee of a raw pointer, reference, or transparent pointer wrapper (`NonNull<T>`).
fn peel_ptr_pointee<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<Ty<'tcx>> {
    peel_pattern(peel_transparent(tcx, ty)).builtin_deref(true)
}

fn is_stdlib_crate(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
    matches!(tcx.crate_name(def_id.krate).as_str(), "core" | "alloc" | "std")
}

/// Whether `ty`, out of a `transmute` of a pointer at `source` in the body of `instance`, is nothing but the
/// address of it: `ptr.addr()` and all that is made of that, like `is_null`.
///
/// Only the standard library can say so. Everybody else may turn the integer into the pointer again, and
/// does, for all that `transmute` is not meant for that. Inlining does not change whose code it is.
pub(crate) fn is_mere_address<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    mir: &mir::Body<'tcx>,
    source: mir::SourceInfo,
    ty: Ty<'tcx>,
) -> bool {
    let scopes = &mir.source_scopes;
    let callee = |at: mir::SourceScope| scopes[at].inlined.map(|(callee, _)| callee.def_id());
    let inlined = callee(source.scope).or_else(|| callee(scopes[source.scope].inlined_parent_scope?));
    peel_transparent(tcx, ty).is_integral()
        && is_stdlib_crate(tcx, inlined.unwrap_or_else(|| instance.def_id()))
}

/// A function of `core` that does nothing but cast what it is given.
#[derive(Clone, Copy)]
enum CastFn {
    /// `pointer::cast` and `NonNull::cast`.
    Pointer,
    /// `mem::transmute_copy`.
    Copy,
}

impl CastFn {
    fn of(tcx: TyCtxt<'_>, def_id: DefId) -> Option<Self> {
        if tcx.crate_name(def_id.krate) != rustc_span::sym::core {
            return None;
        }
        match tcx.opt_item_name(def_id)?.as_str() {
            "cast" => Some(Self::Pointer),
            "transmute_copy" => Some(Self::Copy),
            _ => None,
        }
    }
}

fn emit_word_erasure_error<'tcx>(
    tcx: TyCtxt<'tcx>,
    span: Span,
    erased: Ty<'tcx>,
    storage: Ty<'tcx>,
    value: Ty<'tcx>,
) {
    let mut diag = tcx.dcx().struct_span_err(
        span,
        format!(
            "rustc_codegen_js cannot store `{erased}` in raw word or byte storage (`{storage}`): \
             `{value}` is JavaScript-resident"
        ),
    );
    diag.note(
        "JavaScript-resident values have no linear byte layout; casting them through raw word \
         storage traps on `*mut u8` casts or degrades the type into whole-program linear memory",
    );
    diag.help(
        "box the value with `Box::into_raw(Box::new(value)).cast::<()>()` and store the \
         `*mut ()` handle. Recover it with `Box::from_raw` using the original type",
    );
    diag.emit();
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// A bare u8 pointer may also be a fresh allocation. Only reject byte pointers
    /// originating in a word array or slice. Trace through locals, including the
    /// intermediate cast to u8 and pointer offsets, without looking through arbitrary calls.
    fn has_word_origin(&self, op: &Operand<'tcx>) -> bool {
        let tcx = self.tcx;
        let mut pending = vec![op.clone()];
        let mut seen = HashSet::new();
        while let Some(operand) = pending.pop() {
            if let Some(inner) = peel_ptr_pointee(tcx, self.operand_ty(&operand))
                && (is_concrete_word_storage(tcx, inner) || is_non_byte_word(tcx, inner))
            {
                return true;
            }
            let Some(local) = operand.place().and_then(|p| p.as_local()) else {
                continue;
            };
            if !self.uses.immutable(local) || !seen.insert(local) {
                continue;
            }
            for block in self.mir.basic_blocks.iter() {
                for stmt in &block.statements {
                    let StatementKind::Assign(assignment) = &stmt.kind else {
                        continue;
                    };
                    if assignment.0.as_local() != Some(local) {
                        continue;
                    }
                    match &assignment.1 {
                        Rvalue::Cast(_, src, _) | Rvalue::Use(src, _) => pending.push(src.clone()),
                        Rvalue::CopyForDeref(place) => pending.push(Operand::Copy(*place)),
                        // `add` and its relatives, once they are inlined.
                        Rvalue::BinaryOp(BinOp::Offset, operands) => pending.push(operands.0.clone()),
                        Rvalue::Aggregate(_, fields) => {
                            if let Some(first) = fields.iter().next() {
                                pending.push(first.clone());
                            }
                        }
                        Rvalue::RawPtr(_, place) | Rvalue::Ref(_, _, place) => {
                            let place_ty =
                                self.monomorphize(place.ty(&self.mir.local_decls, tcx).ty);
                            if is_concrete_word_storage(tcx, place_ty)
                                || is_non_byte_word(tcx, place_ty)
                            {
                                return true;
                            }
                            if let Some(inner_local) = place.as_local() {
                                pending.push(Operand::Copy(rustc_middle::mir::Place::from(
                                    inner_local,
                                )));
                            }
                        }
                        _ => {}
                    }
                }
                if let TerminatorKind::Call {
                    func,
                    args,
                    destination,
                    ..
                } = &block.terminator.kind
                    && destination.as_local() == Some(local)
                    && let ty::FnDef(id, _) = self.operand_ty(func).kind()
                    && tcx.crate_name(id.krate) == rustc_span::sym::core
                    && tcx.opt_item_name(id).is_some_and(|name| {
                        matches!(
                            name.as_str(),
                            "cast"
                                | "cast_const"
                                | "cast_mut"
                                | "as_ptr"
                                | "as_mut_ptr"
                                | "as_non_null_ptr"
                                | "new_unchecked"
                                | "new"
                                | "from_ref"
                                | "from_mut"
                                | "add"
                                | "sub"
                                | "offset"
                                | "wrapping_add"
                                | "wrapping_sub"
                                | "wrapping_offset"
                                | "byte_add"
                                | "byte_sub"
                                | "byte_offset"
                                | "wrapping_byte_add"
                                | "wrapping_byte_sub"
                                | "wrapping_byte_offset"
                        )
                    })
                    && let Some(src) = args.first()
                {
                    pending.push(src.node.clone());
                }
            }
        }
        false
    }

    /// The span of the application code that a cast at the current place belongs to, or `None` for
    /// one the standard library makes for itself.
    ///
    /// Inlining moves both into the application's functions, so it is the scope that says whose the
    /// cast is. `pointer::cast` and `transmute_copy` are casts of whoever calls them.
    fn cast_span(&self) -> Option<Span> {
        let tcx = self.tcx;
        let mut at = self.source();
        loop {
            let scope = &self.mir.source_scopes[at.scope];
            if let Some((callee, call_span)) = scope.inlined {
                let callee = callee.def_id();
                if !is_stdlib_crate(tcx, callee) {
                    return Some(at.span);
                }
                CastFn::of(tcx, callee)?;
                at.span = call_span;
            }
            match scope.inlined_parent_scope {
                Some(parent) => at.scope = parent,
                None => break,
            }
        }
        (!is_stdlib_crate(tcx, self.instance.def_id())).then_some(at.span)
    }

    /// Diagnoses a call to a function that is a cast ([`CastFn`]), which without inlining is all
    /// there is of it in the application.
    pub(crate) fn check_cast_call(
        &self,
        func_ty: Ty<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        destination: Place<'tcx>,
    ) {
        let ty::FnDef(id, generic_args) = func_ty.kind() else {
            return;
        };
        let [src] = args else {
            return;
        };
        match CastFn::of(self.tcx, id) {
            Some(CastFn::Pointer) => {
                let target = destination.ty(&self.mir.local_decls, self.tcx).ty;
                self.check_word_cast(&src.node, self.monomorphize(target));
            }
            Some(CastFn::Copy) => {
                if let Some(types) = generic_args.no_bound_vars()
                    && let (Some(from), Some(to)) = (types.types().next(), types.types().nth(1))
                {
                    self.check_word_transmute(Some(&src.node), from, to);
                }
            }
            None => {}
        }
    }

    pub(crate) fn check_word_cast(&self, operand: &Operand<'tcx>, target: Ty<'tcx>) {
        let tcx = self.tcx;
        let Some(span) = self.cast_span() else {
            return;
        };
        let Some(from) = peel_ptr_pointee(tcx, self.operand_ty(operand)) else {
            return;
        };
        let Some(to) = peel_ptr_pointee(tcx, target) else {
            return;
        };
        self.check_ptr_pointees(span, Some(operand), from, to);
    }

    /// Diagnoses `core::mem::transmute` / `transmute_copy` between raw word storage and
    /// JavaScript-resident types (both pointer transmutes and by-value transmutes).
    pub(crate) fn check_word_transmute(
        &self,
        operand: Option<&Operand<'tcx>>,
        from_ty: Ty<'tcx>,
        to_ty: Ty<'tcx>,
    ) {
        let tcx = self.tcx;
        let Some(span) = self.cast_span() else {
            return;
        };
        if let (Some(from), Some(to)) =
            (peel_ptr_pointee(tcx, from_ty), peel_ptr_pointee(tcx, to_ty))
        {
            self.check_ptr_pointees(span, operand, from, to);
            return;
        }
        if is_word_storage(tcx, from_ty)
            && let Some(value) = resident(tcx, to_ty, &mut HashSet::new())
        {
            emit_word_erasure_error(tcx, span, to_ty, from_ty, value);
        } else if is_word_storage(tcx, to_ty)
            && let Some(value) = resident(tcx, from_ty, &mut HashSet::new())
        {
            emit_word_erasure_error(tcx, span, from_ty, to_ty, value);
        }
    }

    fn check_ptr_pointees(
        &self,
        span: Span,
        operand: Option<&Operand<'tcx>>,
        from: Ty<'tcx>,
        to: Ty<'tcx>,
    ) {
        let tcx = self.tcx;
        let from_is_storage = is_word_storage(tcx, from) || word(tcx, from);
        if from_is_storage
            && let Some(value) = resident(tcx, to, &mut HashSet::new())
        {
            if (is_byte_like(tcx, from) || is_byte_slice(tcx, from))
                && !operand.is_some_and(|op| self.has_word_origin(op))
            {
                return;
            }
            emit_word_erasure_error(tcx, span, to, from, value);
            return;
        }
        // Reverse cast: erasing a JS-resident value's pointer into explicit word/array storage.
        // Bare byte pointers (`*mut u8`, `*mut MaybeUninit<u8>`) and byte slices (`[u8]`,
        // `[MaybeUninit<u8>]`) are excluded to avoid false positives on benign byte/allocator casts.
        if (is_concrete_word_storage(tcx, to) || is_non_byte_word(tcx, to))
            && let Some(value) = resident(tcx, from, &mut HashSet::new())
        {
            emit_word_erasure_error(tcx, span, from, to, value);
        }
    }
}
