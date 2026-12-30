//! Control flow: assertions, `const_eval_select`, `catch_unwind` and `#[track_caller]` locations.

use super::*;

/// The span a `#[track_caller]` callee is told it was called from at `source` in `mir`, the body of
/// `instance`. `None` if that is what `instance` was told itself.
///
/// Inlining leaves nothing of a call but the scope of its statements, so the functions between the
/// two are looked for there: the location is the one inside the innermost that is not
/// `#[track_caller]`.
pub(crate) fn caller_span<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    mir: &mir::Body<'tcx>,
    source: mir::SourceInfo,
) -> Option<Span> {
    let own = instance.def.requires_caller_location(tcx).then_some(None);
    mir.caller_location_span(source, own, tcx, Some)
}

/// The file, line and column `Location::caller()` has for `span`.
pub(crate) fn location_parts(tcx: TyCtxt<'_>, span: Span) -> (String, u32, u32) {
    // The outermost macro expansion, which is the location a user recognises.
    let topmost = span.ctxt().outer_expn().expansion_cause().unwrap_or(span);
    let caller = tcx.sess.source_map().lookup_char_pos(topmost.lo());
    let file = caller.file.name.prefer_remapped_unconditionally().to_string();
    (file, caller.line as u32, caller.col_display as u32 + 1)
}

/// The caller location argument the call at the current place passes to a `#[track_caller]` callee.
///
/// The mechanism is three pieces, and this is the middle one:
///
/// 1. `base/` appends [`CALLER_LOCATION_PARAM`] to the parameter list of a function whose
///    `instance.def.requires_caller_location(tcx)` is true;
/// 2. `abi/` (and `base/`, for the panic lang items an `Assert` calls) appends this value to
///    the argument list of a call to such a function;
/// 3. the `caller_location` intrinsic reads the parameter back (see
///    [`Intrinsic::caller_location`]).
///
/// A `#[track_caller]` function passes its *own* `$loc` straight through, which is what makes a
/// location propagate down a chain of them — `panic_bounds_check` reports the indexing expression
/// rather than its own body.
pub(crate) fn caller_location_argument(fx: &FnCx<'_, '_>) -> Expr {
    match caller_span(fx.tcx, fx.instance, fx.mir, fx.source()) {
        Some(span) => caller_location_value(fx, span),
        None => jsast::id(CALLER_LOCATION_PARAM),
    }
}

/// The `Location` of `span`, as a JavaScript value.
///
/// The location type is whatever the `panic_location` lang item is, and its first three fields are
/// the file, the line and the column in that order — `rustc_const_eval`'s `alloc_caller_location`
/// writes them by index, so the order is a guarantee rather than a guess.
fn caller_location_value<'tcx>(fx: &FnCx<'_, 'tcx>, span: Span) -> Expr {
    let tcx = fx.tcx;
    if tcx.lang_items().get(rustc_attr_ir::lang_items::LangItem::PanicLocation).is_none() {
        return fx.zombie(
            "a caller location is needed, but this crate defines no `panic_location` lang item"
                .to_string(),
        );
    }
    let pointer_ty = tcx.caller_location_ty();
    let Some(location_ty) = pointer_ty.builtin_deref(true) else {
        return fx.zombie(format!("the caller location type `{pointer_ty}` is not a reference"));
    };
    let ty::Adt(def, args) = location_ty.kind() else {
        return fx.zombie(format!("the caller location type `{location_ty}` is not a struct"));
    };
    let variant = def.non_enum_variant();
    if variant.fields.len() < 3 {
        return fx.zombie(format!("the caller location type `{location_ty}` has no file field"));
    }

    // The file name field is a *pointer to* `str`, but not always a plain `&'static str`: real
    // `core` stores a `NonNull<str>` so that `Location::file_as_c_str` can read one byte past the
    // end, and `mini_core` stores the reference directly. Both are the same JavaScript string
    // behind zero or more single-field wrappers, so the wrappers are put back the same way a
    // `transmute` into the field's type would put them back.
    let file_ty =
        tcx.normalize_erasing_regions(typing_env(), variant.fields[FieldIdx::ZERO].ty(tcx, args));
    let (inner_file_ty, wrap_file) = target_wrappers(fx, file_ty);
    let points_at_str = value::peel_pattern(inner_file_ty)
        .builtin_deref(true)
        .is_some_and(|pointee| pointee.is_str());
    if !points_at_str {
        return fx.zombie(format!(
            "the caller location type `{location_ty}` stores its file name as `{file_ty}`, which \
             is not supported by rustc_codegen_js"
        ));
    }

    if fx.cgu.opts.strip_locations {
        return fx.cgu.hoist_always(
            crate::naming::LOCATION_PREFIX,
            "loc\u{1}\u{1}0\u{1}0",
            "stripped caller location".to_owned(),
            || {
                jsast::object(vec![
                    (Namer::field_name(variant, FieldIdx::ZERO), wrap_file(jsast::string(""))),
                    (Namer::field_name(variant, FieldIdx::from_u32(1)), jsast::num(0.0)),
                    (Namer::field_name(variant, FieldIdx::from_u32(2)), jsast::num(0.0)),
                ])
            },
        );
    }

    let (file, line, column) = location_parts(tcx, span);

    // A location is by far the most repeated constant a program has — one per `#[track_caller]`
    // call, most of them the same handful of sites, each carrying a whole file path — so it is
    // hoisted into a shared `const` rather than written out at every call. The key is the location
    // itself: the file spelling comes from `--remap-path-prefix` and so is the same in every crate
    // of a program, which is what lets the location `core` and the user's crate both record for an
    // inlined call collapse to one constant at link time.
    //
    // Only the three fields go in the key. The location *type* is the `panic_location` lang item,
    // of which a program has exactly one, so the field names and the wrappers around the file are
    // fixed for the whole program and cannot make two crates disagree about the value.
    fx.cgu.hoist(
        crate::naming::LOCATION_PREFIX,
        &format!("loc\u{1}{file}\u{1}{line}\u{1}{column}"),
        format!("caller location {file}:{line}:{column}"),
        || {
            jsast::object(vec![
                (Namer::field_name(variant, FieldIdx::ZERO), wrap_file(jsast::string(file.clone()))),
                (Namer::field_name(variant, FieldIdx::from_u32(1)), jsast::num(line as f64)),
                (Namer::field_name(variant, FieldIdx::from_u32(2)), jsast::num(column as f64)),
            ])
        },
    )
}

// -------------------------------------------------------------------------------------------
// `transmute`
// -------------------------------------------------------------------------------------------

impl<'tcx> Intrinsic<'_, 'tcx> {
    pub(super) fn control(&self, name: &str) -> Option<Outcome> {
        let tcx = self.fx.tcx;
        Some(match name {
            "abort" | "abort_immediate" => Outcome::Done(vec![jsast::expr_stmt(jsast::rt_call(
                "js_abort",
                vec![jsast::string("rustc_codegen_js: `abort` intrinsic")],
            ))]),
            // Normally rewritten to `TerminatorKind::Unreachable` by `LowerIntrinsics`.
            "unreachable" => {
                Outcome::Done(vec![jsast::trap("rustc_codegen_js: entered unreachable code")])
            }
            // A `debugger` statement would stop every run under attached devtools, which is not
            // what a stray `breakpoint()` inside a library should do.
            "breakpoint" => Outcome::Done(vec![jsast::comment("`breakpoint` intrinsic")]),
            "cold_path" | "assume" | "prefetch_read_data" | "prefetch_write_data"
            | "prefetch_read_instruction" | "prefetch_write_instruction" => {
                Outcome::Done(Vec::new())
            }
            "likely" | "unlikely" | "black_box" | "rustc_peek" => Outcome::Value(self.arg(0)),
            "select_unpredictable" => {
                Outcome::Value(jsast::cond(self.arg(0), self.arg(1), self.arg(2)))
            }
            // Nothing is statically known here, and the runtime checks are all compiled out.
            "is_val_statically_known" | "ub_checks" | "contract_checks" => {
                Outcome::Value(jsast::boolean(false))
            }
            "overflow_checks" => Outcome::Value(jsast::boolean(tcx.sess.overflow_checks())),
            // Normally rewritten to a unit assignment by `LowerIntrinsics`. Dropping a value
            // without running its destructor is a no-op when a garbage collector owns it.
            "forget" => Outcome::Value(jsast::undefined()),
            "assert_inhabited" | "assert_zero_valid" | "assert_mem_uninitialized_valid" => {
                self.assert_valid(name)
            }
            "caller_location" => Outcome::Value(self.caller_location()),
            "const_eval_select" => self.const_eval_select(),
            "catch_unwind" => self.catch_unwind(),
            "return_address" => self.unsupported(
                "`return_address` is not supported by rustc_codegen_js: a JavaScript call stack \
                 has no addresses"
                    .to_string(),
            ),
            _ => return None,
        })
    }

    /// `assert_inhabited` and its siblings: a compile time check that aborts at runtime when it
    /// does not hold.
    pub(super) fn assert_valid(&self, name: &str) -> Outcome {
        let tcx = self.fx.tcx;
        let ty = self.type_at(0);
        let Some(requirement) = ValidityRequirement::from_rustc_intrinsic(Symbol::intern(name)) else {
            return Outcome::Done(Vec::new());
        };
        let holds = tcx
            .check_validity_requirement((requirement, typing_env().as_query_input(ty)))
            .unwrap_or(true);
        if holds {
            return Outcome::Done(Vec::new());
        }
        let message = with_no_trimmed_paths!(match requirement {
            ValidityRequirement::Inhabited => {
                format!("attempted to instantiate uninhabited type `{ty}`")
            }
            ValidityRequirement::Zero => {
                format!("attempted to zero-initialize type `{ty}`, which is invalid")
            }
            _ => format!("attempted to leave type `{ty}` uninitialized, which is invalid"),
        });
        Outcome::Done(vec![jsast::expr_stmt(jsast::rt_call(
            "js_abort",
            vec![jsast::string(message)],
        ))])
    }

    /// `const_eval_select(args, in_const, at_runtime)`. This is codegen, so it is always the
    /// runtime arm, called with its argument tuple splatted the way the `"rust-call"` ABI does.
    pub(super) fn const_eval_select(&self) -> Outcome {
        let tcx = self.fx.tcx;
        let runtime_ty = self.arg_ty(2);
        let ty::FnDef(def_id, generic_args) = runtime_ty.kind() else {
            return self.unsupported(format!(
                "the runtime argument of `const_eval_select` is `{runtime_ty}`, not a function item"
            ));
        };
        let Some(generic_args) = generic_args.no_bound_vars() else {
            return self.unsupported(
                "the runtime argument of `const_eval_select` has bound variables".to_string(),
            );
        };
        let callee =
            Instance::expect_resolve(tcx, typing_env(), def_id, generic_args, self.fx.span());

        let pack_ty = self.arg_ty(0);
        let ty::Tuple(element_tys) = pack_ty.kind() else {
            return self.unsupported(format!(
                "the argument pack of `const_eval_select` is `{pack_ty}`, not a tuple"
            ));
        };
        let pack = self.arg(0);
        let arguments = element_tys
            .iter()
            .enumerate()
            .map(|(i, element_ty)| {
                let element = jsast::index(pack.clone(), jsast::num(i as f64));
                self.fx.cgu.copy(element_ty, element)
            })
            .collect();

        let name = self.fx.cgu.namer.fn_name(callee).into_string();
        Outcome::Value(jsast::call(jsast::id(name), arguments))
    }

    /// `catch_unwind(try_fn, data, catch_fn)`. Under `-Cpanic=abort` nothing can unwind, so this is
    /// the call plus a zero return code — the same shortcut `rustc_codegen_cranelift` takes.
    pub(super) fn catch_unwind(&self) -> Outcome {
        if self.fx.tcx.sess.panic_strategy() != PanicStrategy::Abort {
            return self.unsupported(
                "`catch_unwind` is not supported by rustc_codegen_js: unwinding does not exist in \
                 the JavaScript lowering (build with `-Cpanic=abort`)"
                    .to_string(),
            );
        }
        let call = jsast::call(self.arg(0), vec![self.arg(1)]);
        self.prelude.borrow_mut().push(jsast::expr_stmt(call));
        Outcome::Value(jsast::num(0))
    }

    /// The caller's `Location`, per the `#[track_caller]` mechanism.
    ///
    /// Inside a `#[track_caller]` function it is the hidden parameter the caller passed; anywhere
    /// else `Location::caller()` means "here", so the location of this very call is built inline.
    /// The distinction is the *enclosing* function's, never the intrinsic's own instance.
    pub(super) fn caller_location(&self) -> Expr {
        caller_location_argument(self.fx)
    }

    // ---------------------------------------------------------------------------------------
    // Integers
    // ---------------------------------------------------------------------------------------
}
