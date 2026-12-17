//! Reading a marker call's operands back: constants, statics, closures, locals and the text a value
//! converts to.

use super::*;

/// How a `view_abi::text` value of type `ty` becomes a JavaScript string, or `None` for a type that
/// needs its own `Display`.
///
/// Only the shapes whose `Display` output the runtime reproduces exactly are listed. A number is
/// the case worth being careful about: `String(x)` agrees with Rust's `Display` for every integer,
/// and for a float only because the backend already spells float formatting the way Rust does (see
/// `CONTRACT.md`). An integer wider than 53 bits is a `BigInt`, whose `String()` is also exact.
///
/// A reference is peeled rather than rejected, which is what retires the `(*title)` workaround: a
/// `&&str` reaches this as a reference to a `str` reference, and reading through it is the whole
/// conversion.
pub(super) fn text_conversion<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>, value: Expr) -> Option<Expr> {
    match ty.kind() {
        // A `str` is already a JavaScript string. `alloc`'s `String` is NOT: it is a `Vec` of
        // bytes in the value model, so it is an `Adt` here and takes the `Display` path below.
        ty::Str => Some(value),
        ty::Ref(_, pointee, _) => {
            // Reading through the reference is the conversion, and which spelling that takes is
            // `ptr/`'s to answer: a reference to a value the model keeps in a slot is the slot
            // record, and a reference to anything else already IS the value. This is what retires
            // the `(*title)` workaround.
            let read = match crate::ptr::is_slot(tcx, ty) {
                true => crate::ptr::slot_element(value),
                false => value,
            };
            text_conversion(tcx, pointee, read)
        }
        // A `char` is a code point NUMBER in the value model, so `String(x)` would print the
        // number: `'J'` would render as `74`. Rust's `Display` for a `char` is the character.
        ty::Char => {
            Some(jsast::call(jsast::id("String.fromCodePoint".to_owned()), vec![value]))
        }
        // `String(x)` is Rust's `Display` for every one of these.
        ty::Bool | ty::Int(_) | ty::Uint(_) | ty::Float(_) => {
            Some(jsast::call(jsast::id("String".to_owned()), vec![value]))
        }
        _ => None,
    }
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// The `DefId` of the item named `name` beside `sibling`.
    ///
    /// Used to reach a marker's helper without spelling a path: the two are declared together, so
    /// the parent module is the join.
    pub(super) fn sibling_item(&self, sibling: DefId, name: &str) -> Option<DefId> {
        let parent = self.tcx.parent(sibling);
        self.tcx
            .module_children(parent)
            .iter()
            .find(|child| child.ident.name.as_str() == name)
            .and_then(|child| child.res.opt_def_id())
    }

    /// Where the `view!` that declared this payload was written.
    ///
    /// The payload is a `static` the expansion generated, so its span points into the expansion;
    /// [`rustc_span::Span::source_callsite`] walks that back to the macro call the programmer
    /// wrote, which is what "first use" means in the reference compiler's output.
    ///
    /// Every payload one expansion writes shares that position, and the tie-breaker between them is
    /// the index the emitter numbered the payload with: `__TC_TEMPLATE_2` is the third template the
    /// view mentions, which is where the reference compiler declares it. The span cannot answer
    /// this: a proc macro's output all carries the macro call's span, so every payload of one view
    /// has the same one. A payload whose name ends in no index sorts first among its view's, which
    /// leaves the name order that was there before.
    pub(super) fn source_order(&self, def_id: DefId) -> Option<crate::item::SourceOrder> {
        let loc = crate::names::location_of(self.tcx, self.tcx.def_span(def_id).source_callsite())?;
        let name = self.tcx.item_name(def_id);
        let digits = name.as_str().trim_start_matches(|c: char| !c.is_ascii_digit());
        Some(crate::item::SourceOrder {
            file: loc.file,
            line: loc.line,
            col: loc.col,
            within: digits.parse().unwrap_or(0),
        })
    }

    /// The `static` a marker's first argument is a reference to.
    ///
    /// The reference is a pointer constant, and the allocation its provenance names is the static
    /// itself. Nothing else is accepted: a template payload built at run time is not a payload the
    /// backend can read at compile time.
    pub(super) fn static_argument(&self, arg: Option<&Spanned<mir::Operand<'tcx>>>) -> Option<DefId> {
        let value = self.constant_value(&arg?.node)?;
        let mir::ConstValue::Scalar(mir::interpret::Scalar::Ptr(pointer, _)) = value else {
            return None;
        };
        let (provenance, _) = pointer.prov_and_relative_offset();
        match self.tcx.global_alloc(provenance.alloc_id()) {
            GlobalAlloc::Static(def_id) => Some(def_id),
            _ => None,
        }
    }

    /// The local an instantiated template's `&root` argument ultimately names.
    ///
    /// The argument is a reference, so the local the call receives is a temporary holding the
    /// borrow rather than the template's own local. Chasing the borrow back is what connects a
    /// hole to the `template` call that made it.
    pub(super) fn node_local(&self, operand: &mir::Operand<'tcx>) -> Option<mir::Local> {
        /// How many assignments to follow. A borrow of a borrow of a local is already more than
        /// any expansion writes; the bound is what keeps a malformed body from looping.
        const MAX_STEPS: usize = 8;

        let mut local = operand.place()?.as_local()?;
        for _ in 0..MAX_STEPS {
            if self.templates.borrow().contains_key(&local) {
                return Some(local);
            }
            let Some(next) = self.assigned_from(local) else { return Some(local) };
            local = next;
        }
        Some(local)
    }

    /// The local `local`'s one assignment reads, when that assignment is a borrow or a move.
    pub(super) fn assigned_from(&self, local: mir::Local) -> Option<mir::Local> {
        for block in self.mir.basic_blocks.iter() {
            for statement in &block.statements {
                let mir::StatementKind::Assign(assignment) = &statement.kind else { continue };
                let (place, rvalue) = &**assignment;
                if place.as_local() != Some(local) {
                    continue;
                }
                return match rvalue {
                    mir::Rvalue::Ref(_, _, source) | mir::Rvalue::CopyForDeref(source) => {
                        source.as_local()
                    }
                    mir::Rvalue::Use(operand, _) => operand.place().and_then(|place| place.as_local()),
                    _ => None,
                };
            }
        }
        None
    }

    /// A marker's hole index, which is always a literal in an expansion.
    pub(super) fn constant_u32(&self, operand: &mir::Operand<'tcx>) -> Option<u32> {
        let mir::ConstValue::Scalar(mir::interpret::Scalar::Int(int)) =
            self.constant_value(operand)?
        else {
            return None;
        };
        u32::try_from(int.to_uint(int.size())).ok()
    }

    /// The value of a marker argument that is a constant, however MIR chose to spell it.
    ///
    /// A literal argument does not have to reach the call as an `Operand::Constant`: MIR routinely
    /// assigns it to a temporary first and passes that. Both spellings mean the same constant, so
    /// the temporary is followed back to the assignment that filled it.
    pub(super) fn constant_value(&self, operand: &mir::Operand<'tcx>) -> Option<mir::ConstValue> {
        /// How many assignments to follow, for the same reason [`FnCx::node_local`] has a bound.
        const MAX_STEPS: usize = 8;

        let mut operand = operand.clone();
        for _ in 0..MAX_STEPS {
            if let Some(constant) = operand.constant() {
                let konst = self.monomorphize(constant.const_);
                return konst.eval(self.tcx, typing_env(), constant.span).ok();
            }
            operand = assigned_operand(self.mir, operand.place()?.as_local()?)?;
        }
        None
    }

    /// The two forms of the closure a marker was handed: `(...args) => body(env, ...args)` and the
    /// call `body(env)` alone.
    ///
    /// A `Fn() -> V` takes nothing past its environment and the arrow takes no parameters, which is
    /// the accessor `_$insert` subscribes to. A handler takes the event, and the arrow forwards it,
    /// which is the shape a DOM sink calls a listener with. Every other reactive sink is written
    /// inside an effect and wants the call rather than the arrow.
    ///
    /// # The environment is snapshotted inside a loop
    ///
    /// The arrow closes over whatever expression the environment is, and for a `move` closure that
    /// is the *binding* of a local. Every local is declared once in the function prelude
    /// (`base/`), so a `for` over the rows of a grid assigns a fresh environment array to the
    /// same binding on every turn and each row's handler would read the last row's environment.
    /// The array is rebuilt per iteration; only the name it lands in is shared.
    ///
    /// So a thunk built inside a control flow cycle takes the environment as a parameter of an
    /// immediately invoked wrapper, `(($c) => ($a0) => f($c, $a0))(_25)`, which gives every turn a
    /// binding of its own. Outside a cycle the arrow is emitted bare, because there is nothing to
    /// reassign it. The *call* form is unaffected either way: it runs before the loop moves on.
    ///
    /// # Errors
    ///
    /// Returns a message naming the type that was passed where a closure was expected.
    pub(super) fn closure_thunk(&self, operand: &mir::Operand<'tcx>) -> Result<(Expr, Expr), String> {
        let ty = self.operand_ty(operand);
        let (instance, has_environment) = match ty.kind() {
            ty::Closure(def_id, generic_args) => (Instance::new_raw(def_id, generic_args), true),
            ty::FnDef(def_id, generic_args) => {
                let args = generic_args.no_bound_vars().ok_or_else(|| {
                    format!("the function `{ty}` a hole was given is not free of bound variables")
                })?;
                let instance = Instance::try_resolve(self.tcx, typing_env(), def_id, args)
                    .ok()
                    .flatten()
                    .ok_or_else(|| {
                        format!("the function `{ty}` a hole was given cannot be resolved")
                    })?;
                (instance, false)
            }
            _ => {
                return Err(format!(
                    "a `view-abi` hole was given a `{ty}`, which is neither a closure nor a \
                     function this backend can call"
                ));
            }
        };

        if !self.tcx.is_mir_available(instance.def_id()) {
            return Err(format!("`{ty}` has no MIR, so its body cannot be emitted"));
        }
        // The body's arguments are its environment (for a closure) and then the ones a caller
        // splats out of the `"rust-call"` tuple.
        let mir = self.tcx.instance_mir(instance.def);
        let arity = mir.arg_count.saturating_sub(usize::from(has_environment));

        // Every marker that is handed a closure calls it (`cond`, `effect`, `handler`), so the
        // monomorphization collector has already walked into the body and everything it calls, and
        // the name below is of an item this program has.
        let name = self.cgu.namer.fn_name(instance);

        let params: Vec<String> = (0..arity).map(|index| format!("$a{index}")).collect();
        let name = name.into_string();
        let environment = has_environment.then(|| self.codegen_operand(operand));

        let mut arguments = Vec::with_capacity(arity + 1);
        arguments.extend(environment.clone());
        arguments.extend(params.iter().cloned().map(jsast::id));
        let call = jsast::call(jsast::id(name.clone()), arguments);

        let arrow = match environment {
            Some(environment) if self.in_cycle() => {
                let mut arguments = Vec::with_capacity(arity + 1);
                arguments.push(jsast::id(CAPTURED_ENVIRONMENT));
                arguments.extend(params.iter().cloned().map(jsast::id));
                let inner = jsast::arrow(params, jsast::call(jsast::id(name), arguments));
                jsast::call(
                    jsast::arrow(vec![CAPTURED_ENVIRONMENT.to_owned()], inner),
                    vec![environment],
                )
            }
            _ => jsast::arrow(params, call.clone()),
        };
        Ok((arrow, call))
    }
}
