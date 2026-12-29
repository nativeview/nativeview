//! Calls: resolving the callee of a `Call` terminator and arranging its arguments.
//!
//! # Calling convention
//!
//! Every function takes its MIR arguments as positional JS parameters, in MIR order, and returns
//! its return local. There is no return pointer and no caller location: `#[track_caller]` adds a
//! hidden argument at the Rust ABI level, but nothing in the spike reads `Location::caller()`, so
//! the backend passes and binds only the arguments the MIR body actually declares.
//!
//! The one exception is the `"rust-call"` ABI, which closures and the `Fn*` trait methods use. Its
//! last argument is a tuple that the Rust ABI splats into one argument per element. The backend
//! splats it too (like `rustc_codegen_cranelift`'s `src/abi/mod.rs`), because the shims rustc
//! generates for `FnOnce::call_once` are *written against the splatted signature*: their MIR takes
//! the elements as separate locals. A closure body instead declares the tuple as a single local
//! and marks it `spread_arg`; `base/` rebuilds that local from the individual parameters in the
//! function prelude, so both shapes agree with the same call sites.

use rustc_abi::ExternAbi;
use rustc_middle::mir;
use rustc_middle::ty::{self, Instance};
use rustc_span::Spanned;

use crate::base::FnCx;
use crate::jsast::{self, Expr, Stmt};
use crate::value::typing_env;

/// What a `Call` terminator's callee turned out to be.
pub(crate) enum Callee {
    /// A direct call to another function in this program.
    Direct(String),
    /// A call into the JavaScript runtime shim, `__rt.<name>(...)`.
    Runtime(String),
    /// A call through a value (a function pointer).
    Indirect(Expr),
    /// A call through a trait object's vtable, by absolute vtable slot. See [`VTABLE_DROP_SLOT`].
    Virtual(usize),
    /// Empty drop glue: the call is a no-op.
    Nop,
}

/// The vtable slot holding the drop glue, which `vtable.rs` fills and dropping a `dyn Trait`
/// reads. `rustc_middle::ty::vtable::COMMON_VTABLE_ENTRIES_DROPINPLACE`.
const VTABLE_DROP_SLOT: f64 = 0.0;

impl<'tcx> FnCx<'_, 'tcx> {
    /// Lowers a `Call` terminator's callee and arguments into the statements that perform it.
    ///
    /// Returns the statements to emit before the jump to `target`. The caller has already set the
    /// current span to the callee's `fn_span`; each argument narrows it to its own span.
    pub(crate) fn codegen_call(
        &self,
        func: &mir::Operand<'tcx>,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
        diverges: bool,
    ) -> Vec<Stmt> {
        let tcx = self.tcx;
        let func_ty = self.monomorphize(func.ty(&self.mir.local_decls, tcx));
        // At low MIR optimization levels `pointer::cast`, `NonNull::cast`, and `mem::transmute_copy`
        // remain calls into `core`. Diagnose word-storage erasure here so the error points at the
        // application span rather than `core`'s generic body.
        if let ty::FnDef(id, generic_args) = func_ty.kind()
            && tcx.crate_name(id.krate) == rustc_span::sym::core
            && let [src] = args
        {
            let item_name = tcx.opt_item_name(id);
            match item_name.as_ref().map(|name| name.as_str()) {
                Some("cast") => {
                    let target = self.monomorphize(destination.ty(&self.mir.local_decls, tcx).ty);
                    self.check_word_cast(&src.node, target);
                }
                Some("transmute_copy") => {
                    if let Some(ga) = generic_args.no_bound_vars()
                        && let (Some(src_ty), Some(dst_ty)) =
                            (ga.types().next(), ga.types().nth(1))
                    {
                        self.check_word_transmute(Some(&src.node), src_ty, dst_ty);
                    }
                }
                _ => {}
            }
        }
        let fn_sig = func_ty.fn_sig(tcx);
        let is_rust_call = fn_sig.abi() == ExternAbi::RustCall;
        // Set below, once the callee resolves: a `#[track_caller]` callee takes the caller's
        // `Location` as a hidden trailing argument, and `base/`'s `params` binds it.
        let mut tracks_caller = false;

        let callee = match func_ty.kind() {
            // A `nativeview-js-host` collection marker is recognized here for the same reason: it is an
            // ordinary generic Rust function, which a foreign declaration cannot be. See
            // `crate::interop::map`.
            ty::FnDef(def_id, _) if crate::interop::map::map_section(tcx, def_id).is_some() => {
                let marker = crate::interop::map::map_section(tcx, def_id).expect("just matched");
                return self.codegen_map_marker(&marker, args, destination);
            }
            // A JS-native `Vec`/`RawVec` marker in the patched `alloc` sysroot. See
            // `crate::interop::vec`.
            ty::FnDef(def_id, generic_args)
                if crate::interop::vec::vec_section(tcx, def_id).is_some() =>
            {
                let marker = crate::interop::vec::vec_section(tcx, def_id).expect("just matched");
                return self.codegen_vec_marker(&marker, generic_args, args, destination);
            }
            ty::FnDef(def_id, _)
                if crate::interop::str::str_section(tcx, def_id).is_some() =>
            {
                let marker = crate::interop::str::str_section(tcx, def_id).expect("just matched");
                return self.codegen_str_marker(&marker, args, destination);
            }
            ty::FnDef(def_id, generic_args)
                if crate::interop::alloc_markers::box_section(tcx, def_id).is_some() =>
            {
                let marker =
                    crate::interop::alloc_markers::box_section(tcx, def_id).expect("just matched");
                return self.codegen_box_marker(&marker, generic_args, args, destination);
            }
            ty::FnDef(def_id, generic_args)
                if crate::interop::alloc_markers::rc_section(tcx, def_id).is_some() =>
            {
                let marker =
                    crate::interop::alloc_markers::rc_section(tcx, def_id).expect("just matched");
                return self.codegen_rc_marker(&marker, generic_args, args, destination);
            }
            ty::FnDef(def_id, _)
                if crate::interop::hmap::hmap_section(tcx, def_id).is_some() =>
            {
                let marker = crate::interop::hmap::hmap_section(tcx, def_id).expect("just matched");
                return self.codegen_hmap_marker(&marker, args, destination);
            }
            ty::FnDef(def_id, generic_args)
                if !args.is_empty()
                    && generic_args
                        .no_bound_vars()
                        .and_then(|ga| {
                            crate::intrinsics::is_same_size_transmute_copy(tcx, def_id, ga)
                        })
                        .is_some() =>
            {
                let (src_ty, dst_ty) = generic_args
                    .no_bound_vars()
                    .and_then(|ga| crate::intrinsics::is_same_size_transmute_copy(tcx, def_id, ga))
                    .expect("just matched");
                let src_ref = self.codegen_operand(&args[0].node);
                let val = if crate::value::is_zst(tcx, src_ty) {
                    jsast::undefined()
                } else if crate::value::is_indirect(tcx, src_ty) {
                    src_ref
                } else if matches!(src_ref, Expr::Ident(_)) {
                    crate::ptr::slot_element(src_ref)
                } else {
                    let s = jsast::id(self.temp_name());
                    jsast::seq(vec![
                        jsast::assign(s.clone(), src_ref),
                        crate::ptr::slot_element(s),
                    ])
                };
                let transmuted = crate::intrinsics::codegen_transmute(self, src_ty, dst_ty, val);
                let out = if crate::value::needs_clone(tcx, dst_ty) {
                    crate::value::clone_expr(self.cgu, dst_ty, transmuted)
                } else {
                    transmuted
                };
                return self.write_place(destination, out);
            }
            ty::FnDef(def_id, generic_args) => {
                if tcx.is_foreign_item(def_id) {
                    if fn_sig.abi() == ExternAbi::Rust {
                        let symbol = tcx.symbol_name(Instance::mono(tcx, def_id)).name;
                        if jsast::is_plain_ident(symbol) {
                            Callee::Direct(symbol.to_owned())
                        } else {
                            return vec![jsast::expr_stmt(self.zombie(format!(
                                "foreign symbol `{symbol}` is not supported by rustc_codegen_js"
                            )))];
                        }
                    } else {
                        let symbol_sym = tcx
                            .codegen_fn_attrs(def_id)
                            .symbol_name
                            .unwrap_or_else(|| tcx.item_name(def_id));
                        let symbol = symbol_sym.as_str();
                        if jsast::is_plain_ident(symbol) {
                            Callee::Runtime(symbol.to_owned())
                        } else {
                            return vec![jsast::expr_stmt(self.zombie(format!(
                                "foreign symbol `{symbol}` is not supported by rustc_codegen_js"
                            )))];
                        }
                    }
                } else {
                    let Some(bound_free_args) = generic_args.no_bound_vars() else {
                        return vec![jsast::expr_stmt(self.zombie(format!(
                            "cannot call `{func_ty}`, whose generic arguments are not free of \
                             bound variables"
                        )))];
                    };
                    // Not `expect_resolve`: an unresolvable callee is a diagnostic on this call,
                    // not an ICE in the backend.
                    let instance = match Instance::try_resolve(
                        tcx,
                        typing_env(),
                        def_id,
                        bound_free_args,
                    ) {
                        Ok(Some(instance)) => instance,
                        Ok(None) | Err(_) => {
                            return vec![jsast::expr_stmt(
                                self.zombie(format!("cannot resolve a call to `{func_ty}`")),
                            )];
                        }
                    };
                    tracks_caller = instance.def.requires_caller_location(tcx);
                    match instance.def {
                        ty::InstanceKind::Intrinsic(def_id) => {
                            // A native lowering wins; it produces the whole statement list, the
                            // write to `destination` included.
                            if let Some(stmts) = crate::intrinsics::codegen_intrinsic(
                                self,
                                instance,
                                args,
                                &destination,
                            ) {
                                return stmts;
                            }
                            // Otherwise fall back to the intrinsic's own MIR body. What the
                            // collector emitted for it is an `InstanceKind::Item`, so the name has
                            // to be built from that and not from this `Intrinsic` instance, which
                            // no item is ever emitted under.
                            //
                            // The gate must mirror the mono collector's own rule: a
                            // `must_be_overridden` intrinsic is never collected, so naming its
                            // fallback here would emit a call to a function that does not exist
                            // (`is_mir_available` alone can disagree with the collector on those).
                            let must_override = tcx
                                .intrinsic(def_id)
                                .is_some_and(|intrinsic| intrinsic.must_be_overridden);
                            if !must_override && tcx.is_mir_available(def_id) {
                                let fallback = Instance::new_raw(def_id, instance.args);
                                Callee::Direct(self.cgu.namer.fn_name(fallback).into_string())
                            } else {
                                return vec![jsast::expr_stmt(self.zombie(format!(
                                    "intrinsic `{}` is not supported by rustc_codegen_js",
                                    tcx.item_name(def_id)
                                )))];
                            }
                        }
                        // `idx` is an absolute vtable slot: `first_method_vtable_slot` counts the
                        // three header entries before the first method, so it indexes the array
                        // `vtable.rs` builds directly.
                        ty::InstanceKind::Virtual(_, idx) => Callee::Virtual(idx),
                        ty::InstanceKind::Shim(ty::ShimKind::DropGlue(_, None)) => Callee::Nop,
                        _ => Callee::Direct(self.cgu.namer.fn_name(instance).into_string()),
                    }
                }
            }
            ty::FnPtr(..) => Callee::Indirect(self.codegen_operand(func)),
            _ => {
                return vec![jsast::expr_stmt(
                    self.zombie(format!("cannot call a value of type `{func_ty}`")),
                )];
            }
        };

        if let Callee::Nop = callee {
            return Vec::new();
        }

        let mut arguments = if is_rust_call {
            self.splat_rust_call_args(args)
        } else {
            // Each argument reports against its own span rather than the callee's.
            args.iter().map(|arg| self.at(arg.span, || self.codegen_operand(&arg.node))).collect()
        };
        if tracks_caller {
            arguments.push(crate::intrinsics::caller_location_argument(self, self.span()));
        }

        // A virtual call reads its receiver three times (twice for the vtable, once for the
        // pointer), so the receiver goes into a hoisted temporary first.
        let mut out = Vec::new();
        let call = match callee {
            Callee::Direct(name) => {
                while matches!(arguments.last(), Some(Expr::Undefined)) {
                    arguments.pop();
                }
                jsast::call(jsast::id(name), arguments)
            }
            Callee::Runtime(name) => jsast::rt_call(name, arguments),
            Callee::Indirect(target) => jsast::call(target, arguments),
            Callee::Virtual(idx) => {
                let Some((receiver, rest)) = arguments.split_first() else {
                    return vec![jsast::expr_stmt(
                        self.zombie("a virtual call takes at least a receiver".to_string()),
                    )];
                };
                let (bind, receiver) = self.temp(receiver.clone());
                out.push(bind);
                // `VTableShim` (by-value `dyn Trait`, e.g. `Box<dyn FnOnce>::call_once`) and raw
                // smart-pointer receivers (`self: Box<Self>`) expect a raw pointer slot
                // `{ buf, off }`, whereas `unsize.rs` stores aggregate receivers as bare objects.
                let needs_raw_receiver = args.first().is_some_and(|arg| {
                    let mut ty = crate::value::peel_pattern(self.operand_ty(&arg.node));
                    while let Some((_, inner)) = crate::value::transparent_field_indexed(self.tcx, ty) {
                        ty = crate::value::peel_pattern(inner);
                    }
                    matches!(ty.kind(), ty::Dynamic(..) | ty::RawPtr(..))
                });
                let data_ptr = jsast::member(receiver.clone(), "ptr");
                let data_arg = if needs_raw_receiver {
                    jsast::rt_call("unref", vec![data_ptr])
                } else {
                    data_ptr
                };
                let mut call_args = vec![data_arg];
                call_args.extend(rest.iter().cloned());
                while call_args.len() > 1 && matches!(call_args.last(), Some(Expr::Undefined)) {
                    call_args.pop();
                }
                jsast::call(vtable_slot(receiver, idx as f64), call_args)
            }
            Callee::Nop => unreachable!("handled above"),
        };

        if diverges {
            // A call that never returns: the shim's `js_abort` throws, so nothing follows it.
            // In minified builds omit the dead trailing throw to save code size.
            out.push(jsast::expr_stmt(call));
            if !self.cgu.opts.minify {
                out.push(jsast::throw_error("rustc_codegen_js: diverging call returned"));
            }
        } else {
            out.extend(self.write_place(destination, call));
        }
        out
    }

    /// Dropping a value behind a `&dyn Trait`: the null checked call through vtable slot 0.
    ///
    /// The seam `base/`'s `TerminatorKind::Drop` uses once the place being dropped turns out to
    /// have a `dyn` type. `value` is the fat pointer; slot 0 is `null` exactly when the concrete
    /// type needs no drop, so the check is what keeps a trivially droppable type free.
    pub(crate) fn codegen_dyn_drop(&self, value: Expr) -> Vec<Stmt> {
        let (bind, receiver) = self.temp(value);
        let slot = vtable_slot(receiver.clone(), VTABLE_DROP_SLOT);
        vec![
            bind,
            jsast::if_(
                jsast::binary(jsast::BinOp::StrictNe, slot.clone(), jsast::null()),
                vec![jsast::expr_stmt(jsast::call(
                    slot,
                    vec![jsast::member(receiver, "ptr")],
                ))],
            ),
        ]
    }

    /// Splats the argument tuple of a `"rust-call"` callee into one argument per element.
    fn splat_rust_call_args(&self, args: &[Spanned<mir::Operand<'tcx>>]) -> Vec<Expr> {
        let (self_arg, pack) = match args {
            [pack] => (None, pack),
            [self_arg, pack] => (Some(self_arg), pack),
            _ => {
                return vec![
                    self.zombie("a `\"rust-call\"` function takes one or two arguments".to_string()),
                ];
            }
        };

        let mut out = Vec::new();
        out.extend(self_arg.map(|arg| self.at(arg.span, || self.codegen_operand(&arg.node))));

        self.at(pack.span, || {
            let pack = &pack.node;
            let pack_ty = self.monomorphize(pack.ty(&self.mir.local_decls, self.tcx));
            let ty::Tuple(element_tys) = pack_ty.kind() else {
                out.push(self.zombie(format!(
                    "the argument pack of a `\"rust-call\"` function is `{pack_ty}`, not a tuple"
                )));
                return;
            };

            // The pack is read as a place, so repeating the expression per element is free; each
            // element is copied exactly as `Operand::Copy` of that field would be.
            let pack_value = self.codegen_operand_aliased(pack);
            for (i, element_ty) in element_tys.iter().enumerate() {
                if crate::value::is_zst(self.tcx, element_ty) {
                    out.push(jsast::undefined());
                    continue;
                }
                let element = jsast::index(pack_value.clone(), jsast::num(i as f64));
                out.push(if crate::value::needs_clone(self.tcx, element_ty) {
                    crate::value::clone_expr(self.cgu, element_ty, element)
                } else {
                    element
                });
            }
        });
        out
    }
}

/// `receiver.meta[slot]`: one entry of the vtable a fat pointer carries.
fn vtable_slot(receiver: Expr, slot: f64) -> Expr {
    jsast::index(jsast::member(receiver, "meta"), jsast::num(slot))
}
