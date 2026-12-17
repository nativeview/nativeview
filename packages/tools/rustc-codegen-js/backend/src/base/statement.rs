//! Basic blocks: their statements, the effects of their terminators, drops and assertion failures.

use super::*;

/// What a failed assertion says when the program defines no panic lang item to say it.
fn assert_message<O>(msg: &AssertKind<O>) -> &'static str {
    match msg {
        AssertKind::BoundsCheck { .. } => "index out of bounds",
        AssertKind::DivisionByZero(..) => "attempt to divide by zero",
        AssertKind::RemainderByZero(..) => {
            "attempt to calculate the remainder with a divisor of zero"
        }
        AssertKind::OverflowNeg(..) => "attempt to negate with overflow",
        AssertKind::Overflow(..) => "attempt to compute with overflow",
        _ => "assertion failed",
    }
}

impl<'a, 'tcx> FnCx<'a, 'tcx> {
    /// One basic block, as the payload and the edge the structurizer takes it apart into.
    ///
    /// `bb` is the block's MIR number, which the lowerings read back through [`FnCx::in_cycle`].
    pub(crate) fn codegen_block(
        &self,
        bb: BasicBlock,
        data: &BasicBlockData<'tcx>,
        blocks: &Blocks,
    ) -> (Vec<Stmt>, Term<Scrutinee<'tcx>>) {
        self.block.set(bb);
        let mut stmts = Vec::new();
        // `-Cllvm-args=js-line-comments`: one `// file.rs:LINE` per run of statements that came
        // from the same line, which is where a source map would point. Emitted here, at the seam
        // where a statement's span is still in hand and the run it produced is a contiguous slice.
        let mut lines = LineComments::new(self.tcx);
        // `-Cllvm-args=js-source-map=on`: the same runs, marked rather than commented. A marker
        // prints nothing, so the two options are independent.
        let mut locs = Locs::new(self.tcx);
        for statement in &data.statements {
            lines.at(&mut stmts, statement.source_info.span);
            locs.at(&mut stmts, statement.source_info.span);
            stmts.extend(self.codegen_statement(statement));
        }
        // The two halves run in this order and neither lowers what the other does: a terminator's
        // statements and the value its edge branches on are disjoint parts of it.
        lines.at(&mut stmts, data.terminator.source_info.span);
        locs.at(&mut stmts, data.terminator.source_info.span);
        stmts.extend(self.terminator_stmts(&data.terminator));
        // A marker with nothing after it says nothing, and would only get in the way of the
        // peepholes that look at what a block ends with.
        while matches!(stmts.last(), Some(Stmt::Loc(_))) {
            stmts.pop();
        }
        (stmts, self.terminator_term(&data.terminator, blocks))
    }

    /// `StatementKind::SetDiscriminant`: the variant of an already built enum place is changed
    /// without its fields being rewritten.
    ///
    /// Where the value *is* its tag -- a fieldless enum, whatever its `repr` -- there is nothing to
    /// change in place and the whole place is written instead. Where the value is an object, only
    /// the tag key moves; the keys of the variant the value used to hold stay where they are,
    /// because MIR writes the new variant's fields as separate statements and says nothing about
    /// the old ones.
    pub(super) fn codegen_set_discriminant(
        &self,
        place: mir::Place<'tcx>,
        variant_index: rustc_abi::VariantIdx,
    ) -> Vec<Stmt> {
        let (target, ty) = self.codegen_place(place);
        let (Some(repr), Some(tag)) = (
            crate::value::enum_repr(self.tcx, ty),
            crate::value::variant_tag(self.tcx, ty, variant_index),
        ) else {
            return vec![jsast::expr_stmt(self.zombie(format!(
                "the discriminant of `{ty}`, which is not an enum, cannot be set"
            )))];
        };
        match repr {
            // The two object shapes: a payload-carrying enum, and a coroutine, whose upvars and
            // saved locals sit beside the tag and outlive the state change.
            crate::value::EnumRepr::Tag { fieldless: false } | crate::value::EnumRepr::State => {
                vec![jsast::assign_stmt(
                    jsast::member(self.read(&target), crate::value::TAG),
                    tag,
                )]
            }
            crate::value::EnumRepr::Number | crate::value::EnumRepr::Tag { fieldless: true } => {
                self.write_place(place, tag)
            }
        }
    }

    pub(super) fn codegen_statement(&self, statement: &Statement<'tcx>) -> Vec<Stmt> {
        self.span.set(statement.source_info.span);
        match &statement.kind {
            StatementKind::Assign(assignment) => {
                // An argument on its way to a marker that reads it at codegen time. Emitting it
                // would be a dead store, and a dead store naming a `static` is what keeps that
                // `static` in the program.
                if assignment.0.as_local().is_some_and(|local| self.is_consumed(local)) {
                    return Vec::new();
                }
                let value = self.codegen_rvalue(&assignment.1, assignment.0.as_local());
                self.write_place(assignment.0, value)
            }
            StatementKind::SetDiscriminant { place, variant_index } => {
                self.codegen_set_discriminant(**place, *variant_index)
            }
            StatementKind::Intrinsic(intrinsic) => match &**intrinsic {
                // `assume` only guides optimizations.
                rustc_middle::mir::NonDivergingIntrinsic::Assume(_) => Vec::new(),
                // `LowerIntrinsics` rewrites a call to `copy_nonoverlapping` into this statement,
                // which is the form nearly every real caller arrives in; the intrinsic arm in
                // `intrinsics/` serves the crate that declares the intrinsic itself.
                rustc_middle::mir::NonDivergingIntrinsic::CopyNonOverlapping(copy) => {
                    let pointer_ty = self.operand_ty(&copy.src);
                    let Some(pointee) = pointer_ty.builtin_deref(true) else {
                        return vec![jsast::expr_stmt(self.zombie(format!(
                            "`copy_nonoverlapping` was called on `{pointer_ty}`, which is not a \
                             pointer"
                        )))];
                    };
                    let dst = self.codegen_operand(&copy.dst);
                    let src = self.codegen_operand(&copy.src);
                    let count = self.codegen_operand(&copy.count);
                    crate::ptr::copy(self, pointee, dst, src, count, false)
                }
            },
            StatementKind::StorageAlloc(_)
            | StatementKind::StorageLive(_)
            | StatementKind::StorageDead(_)
            | StatementKind::ConstEvalCounter
            | StatementKind::Nop
            | StatementKind::FakeRead(..)
            | StatementKind::PlaceMention(..)
            | StatementKind::BackwardIncompatibleDropHint { .. }
            | StatementKind::AscribeUserType(..) => Vec::new(),
            // Everything above is a statement with nothing to emit. Anything else is a statement
            // the backend does not know, and skipping it silently would miscompile the body.
            other => vec![jsast::expr_stmt(self.zombie(format!(
                "`{}` statements are not supported by rustc_codegen_js",
                other.name()
            )))],
        }
    }

    /// What a terminator runs before it transfers control: a call, an assertion, drop glue.
    ///
    /// The half of the old `codegen_terminator` that is *not* the edge. Terminators that only
    /// branch — `Goto`, `SwitchInt`, `Return` — contribute nothing here; the value a `SwitchInt`
    /// branches on is lowered by [`FnCx::terminator_term`], as part of the edge it belongs to.
    pub(super) fn terminator_stmts(&self, terminator: &Terminator<'tcx>) -> Vec<Stmt> {
        self.span.set(terminator.source_info.span);
        match &terminator.kind {
            TerminatorKind::Goto { .. }
            | TerminatorKind::SwitchInt { .. }
            | TerminatorKind::Return
            | TerminatorKind::Unreachable
            | TerminatorKind::FalseEdge { .. }
            | TerminatorKind::FalseUnwind { .. }
            | TerminatorKind::UnwindResume
            | TerminatorKind::UnwindTerminate(_) => Vec::new(),
            TerminatorKind::Call { func, args, destination, target, fn_span, .. } => {
                self.at(*fn_span, || self.codegen_call(func, args, *destination, target.is_none()))
            }
            TerminatorKind::Assert { cond, expected, msg, .. } => {
                if !self.tcx.sess.overflow_checks() && msg.is_optional_overflow_check() {
                    return Vec::new();
                }
                let condition = self.codegen_operand(cond);
                let failed = if *expected { jsast::not(condition) } else { condition };
                vec![jsast::if_(failed, self.codegen_assert_failure(msg))]
            }
            TerminatorKind::Drop { place, .. } => self.codegen_drop(*place),
            other => vec![jsast::expr_stmt(self.zombie(format!(
                "`{}` terminators are not supported by rustc_codegen_js",
                other.name()
            )))],
        }
    }

    /// A `Drop` terminator: the call to the type's drop glue.
    ///
    /// The glue is resolved, never inspected. `Instance::resolve_drop_glue` answers with either
    /// the empty shim — nothing in this type needs dropping, so the terminator is a jump and
    /// nothing else — or the glue function rustc synthesizes, which arrives as an ordinary mono
    /// item and lowers like any other function. Recursive field glue, drop order and the call to
    /// `Drop::drop` itself are all inside that synthesized body; the backend never rebuilds them.
    ///
    /// The argument is the *reference* to the place. Every type that needs dropping is indirect,
    /// so that reference is the place's own JavaScript object and the `Deref` the glue's MIR
    /// starts with is a no-op.
    pub(super) fn codegen_drop(&self, place: mir::Place<'tcx>) -> Vec<Stmt> {
        let ty = self.monomorphize(place.ty(&self.mir.local_decls, self.tcx).ty);
        let glue = Instance::resolve_drop_glue(self.tcx, ty);

        if let ty::InstanceKind::Shim(ty::ShimKind::DropGlue(_, None)) = glue.def {
            return Vec::new();
        }
        if let ty::Dynamic(..) = ty.kind() {
            // A trait object's glue is slot 0 of the receiver's vtable, called with the data
            // pointer and skipped when the slot is null. `&*place` on an unsized pointee is the
            // fat pointer itself, metadata included.
            return self.codegen_dyn_drop(self.codegen_ref(place));
        }

        let argument = self.codegen_ref(place);
        let glue_name = self.cgu.namer.fn_name(glue).into_string();
        vec![jsast::expr_stmt(jsast::call(jsast::id(glue_name), vec![argument]))]
    }

    /// The body of the `if` an `Assert` terminator guards: the panic it fails with.
    ///
    /// Rust's panics are lang items, so a failed assertion is an ordinary call to an ordinary
    /// function — `panic_bounds_check(index, len)` — whenever the program defines one. The
    /// `#[track_caller]` those functions carry adds a caller location argument at the Rust ABI
    /// level, but the backend passes and binds only the arguments a callee's MIR declares, on both
    /// sides of every call, so the two agree and the location is simply absent (see `abi/`).
    ///
    /// A program that declared no such lang item aborts through the shim with a static message.
    pub(super) fn codegen_assert_failure(&self, msg: &mir::AssertKind<mir::Operand<'tcx>>) -> Vec<Stmt> {
        let (lang_item, args) = match msg {
            AssertKind::BoundsCheck { len, index } => (LangItem::PanicBoundsCheck, vec![index, len]),
            AssertKind::MisalignedPointerDereference { required, found } => {
                (LangItem::PanicMisalignedPointerDereference, vec![required, found])
            }
            AssertKind::InvalidEnumConstruction(source) => {
                (LangItem::PanicInvalidEnumConstruction, vec![source])
            }
            other => (other.panic_function(), Vec::new()),
        };

        // A lang item with generics of its own is not the shape the call below assumes; the shim
        // is the safe answer rather than a resolution that could go wrong.
        let panic = self
            .tcx
            .lang_items()
            .get(lang_item)
            .filter(|def_id| self.tcx.generics_of(*def_id).count() == 0);

        match panic {
            Some(def_id) => {
                let panic = Instance::mono(self.tcx, def_id);
                let name = self.cgu.namer.fn_name(panic).into_string();
                let mut arguments: Vec<Expr> =
                    args.iter().map(|arg| self.codegen_operand(arg)).collect();
                // The panic lang items are `#[track_caller]`, so they take the location of the
                // expression that failed as a hidden trailing argument.
                if panic.def.requires_caller_location(self.tcx) {
                    arguments.push(crate::intrinsics::caller_location_argument(self, self.span()));
                }
                vec![jsast::expr_stmt(jsast::call(jsast::id(name), arguments))]
            }
            None => vec![jsast::expr_stmt(jsast::rt_call(
                "js_abort",
                vec![jsast::string(assert_message(msg))],
            ))],
        }
    }
}
