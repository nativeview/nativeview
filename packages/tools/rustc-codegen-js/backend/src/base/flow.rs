//! A function body's control flow: structuring the block graph, or the dispatch loop when the
//! graph cannot be structured, and the terminators that end each block.

use super::*;

/// The names a finished body declares for itself, at the level the prelude would declare them.
///
/// `js-scoped-lets` moves the declaration of a single-assignment local to its assignment; the
/// prelude then has to leave that name alone, or the two declarations collide.
pub(super) fn declared_names(body: &[Stmt]) -> std::collections::HashSet<String> {
    body.iter()
        .filter_map(|stmt| match stmt {
            Stmt::Const(name, _) | Stmt::Let(name, _) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// Every identifier a finished body mentions, read or written.
///
/// What the prelude declares is filtered through this: after the expression queue has run, a local
/// whose one assignment was inlined into the one expression that read it is gone from the body,
/// and so is the `let` that would have declared it.
pub(super) fn mentioned_names(body: &[Stmt]) -> std::collections::HashSet<String> {
    let mut names = std::collections::HashSet::new();
    for stmt in body {
        jsast::visit_idents(stmt, &mut |name| {
            names.insert(name.to_string());
        });
    }
    names
}

/// Which blocks of a body lie on a control flow cycle, indexed by block number.
///
/// The graph is the one `cfg::build` hands the structurizer -- every non-cleanup block, and
/// only the edges between two of them -- so "inside a loop" here means the same thing as "inside a
/// loop" in the emitted JavaScript. Cleanup blocks are never lowered, so they are never asked
/// about, and they stay `false`.
///
/// Tarjan's algorithm, run iteratively because a MIR body can be deeper than the stack: a block is
/// on a cycle when its strongly connected component has more than one member, or when it is its own
/// successor.
pub(super) fn cyclic_blocks(mir: &Body<'_>) -> Vec<bool> {
    let count = mir.basic_blocks.len();
    let mut successors: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (bb, data) in mir.basic_blocks.iter_enumerated() {
        if data.is_cleanup {
            continue;
        }
        for target in data.terminator.successors() {
            if !mir.basic_blocks[target].is_cleanup {
                successors[bb.as_usize()].push(target.as_usize());
            }
        }
    }

    let mut cyclic = vec![false; count];
    // The depth first numbering, `None` for a block the walk has not reached yet, and the lowest
    // number reachable from a block's subtree through at most one back edge.
    let mut index: Vec<Option<usize>> = vec![None; count];
    let mut low = vec![0usize; count];
    let mut on_component = vec![false; count];
    // The blocks whose component is still open, and the walk's own stack of `(block, successor)`.
    let mut component: Vec<usize> = Vec::new();
    let mut work: Vec<(usize, usize)> = Vec::new();
    let mut next = 0;

    for root in 0..count {
        if index[root].is_some() || mir.basic_blocks[BasicBlock::from_usize(root)].is_cleanup {
            continue;
        }
        index[root] = Some(next);
        low[root] = next;
        next += 1;
        component.push(root);
        on_component[root] = true;
        work.push((root, 0));

        while let Some((node, cursor)) = work.pop() {
            if let Some(&target) = successors[node].get(cursor) {
                work.push((node, cursor + 1));
                match index[target] {
                    None => {
                        index[target] = Some(next);
                        low[target] = next;
                        next += 1;
                        component.push(target);
                        on_component[target] = true;
                        work.push((target, 0));
                    }
                    Some(number) if on_component[target] => low[node] = low[node].min(number),
                    Some(_) => {}
                }
                continue;
            }

            // Every successor is done, so this block's component is complete when nothing below it
            // reached higher up than the block itself.
            if Some(low[node]) == index[node] {
                let start = component
                    .iter()
                    .rposition(|member| *member == node)
                    .expect("an open block is on the component stack");
                let members = component.split_off(start);
                for &member in &members {
                    on_component[member] = false;
                }
                if members.len() > 1 || successors[node].contains(&node) {
                    for member in members {
                        cyclic[member] = true;
                    }
                }
            }
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[node]);
            }
        }
    }
    cyclic
}

impl<'a, 'tcx> FnCx<'a, 'tcx> {
    /// The whole function body: local declarations, then the structured control flow.
    pub(super) fn codegen_body(&self) -> Vec<Stmt> {
        // The body is lowered first: it is what decides how many temporaries get hoisted, and —
        // once the expression queue has run — which locals are left to declare at all.
        let (body, structure_temps) = self.codegen_control_flow();
        // A shared effect buffers its holes until the last one arrives (`abi/`). One still
        // waiting means writes were buffered and never emitted, so the DOM this body builds is
        // missing them; that is a defect in the payload or in this pass, not an optimization that
        // did not fire, and it is reported rather than left silent.
        for instantiation in self.templates.borrow().values() {
            if let Some(group) = instantiation.incomplete_group() {
                self.span.set(self.mir.span);
                self.zombie(format!(
                    "the holes of `view!` effect group {group} are not all filled in this body, so \
                     the effect that carries them was never emitted"
                ));
            }
        }
        let mentioned = mentioned_names(&body);

        // Every local is declared once, up front: the cases of a dispatch's `switch` share a
        // block scope, so a `let` inside a case would collide with the same `let` in another.
        //
        // A boxed local is declared as the empty array that is its box; a boxed *parameter* is
        // already bound by the signature, so its box is built by a prelude statement instead.
        let mut declarations = Vec::new();
        let mut prelude = Vec::new();
        for local in self.mir.local_decls.indices() {
            let is_param = local.as_usize() >= 1 && local.as_usize() <= self.mir.arg_count;
            let boxed = self.is_boxed(local);
            match (is_param, self.spread_arity(local)) {
                // Rebuild the splatted `"rust-call"` tuple from the individual parameters.
                (true, Some(arity)) => {
                    let elements =
                        (0..arity).map(|i| jsast::id(self.spread_param(local, i))).collect();
                    declarations.push((self.local_name(local), Some(jsast::array(elements))));
                }
                (true, None) => {
                    if boxed {
                        let name = jsast::id(self.local_name(local));
                        prelude.push(jsast::assign_stmt(
                            name.clone(),
                            jsast::array(vec![name]),
                        ));
                    }
                }
                (false, _) => {
                    let init = boxed.then(|| jsast::array(Vec::new()));
                    declarations.push((self.local_name(local), init));
                }
            }
        }
        declarations.extend(self.temps.borrow().iter().map(|name| (name.clone(), None)));
        declarations.extend(structure_temps.into_iter().map(|name| (name, None)));

        // A name the finished body never mentions has nothing to declare: the expression queue
        // inlined the temporary that carried it, or destination passing took its assignment away.
        // Declaring a name the body still *reads* matters even when nothing assigns it, so the
        // test is on mentions rather than on assignments. A name the body declares for itself
        // (`js-scoped-lets`) must not be declared twice.
        if crate::opts::get().queue {
            let scoped = declared_names(&body);
            declarations.retain(|(name, _)| mentioned.contains(name) && !scoped.contains(name));
        }

        let mut out = Vec::new();
        if !declarations.is_empty() {
            out.push(jsast::lets(declarations));
        }
        out.extend(prelude);
        out.extend(body);
        out
    }

    /// The body's control flow graph, rebuilt as structured JavaScript.
    ///
    /// Returns the statements and the names of the temporaries the structurizer introduced, which
    /// the prelude declares alongside the locals.
    ///
    /// The structurizer handles the shapes it cannot nest — an irreducible graph, one that would
    /// nest past its depth limit — by falling back to a dispatch loop on its own, so an `Err` here
    /// means the *graph* was not one it can read, which would be a bug in `body::cfg`. Lowering
    /// the body again as a flat dispatch is the one thing left to try, and it is tried silently:
    /// there is nothing a user of the backend could do about it. The abandoned attempt leaves its
    /// hoisted temporaries declared and its zombies recorded, which costs a few unused `let`s and
    /// a duplicated diagnostic on a path that is not supposed to be reachable at all.
    pub(super) fn codegen_control_flow(&self) -> (Vec<Stmt>, Vec<String>) {
        if !matches!(crate::opts::get().structure, Structure::Trampoline)
            && let Some(body) = self.structure_body(false) {
                return body;
            }
        if let Some(body) = self.structure_body(true) {
            return body;
        }

        self.span.set(self.mir.span);
        let message = "this function's control flow cannot be lowered by rustc_codegen_js";
        (vec![jsast::expr_stmt(self.zombie(message.to_string()))], Vec::new())
    }

    /// One attempt at rebuilding the body, as regions or as one flat dispatch loop.
    ///
    /// The expression queue runs *between* the structurizer and `body/emit.rs`, on the region tree:
    /// that is the one representation in which the statements of a straight-line run are adjacent
    /// and the boundaries the queue has to stop at are explicit. See `body/queue/`.
    pub(super) fn structure_body(&self, force_dispatch: bool) -> Option<(Vec<Stmt>, Vec<String>)> {
        let options = StructureOptions { force_dispatch, ..StructureOptions::default() };
        let structured = nativeview_structurizer::structure(cfg::build(self)?, &options).ok()?;

        let region = if crate::opts::get().queue {
            crate::body::queue::run(self, &self.uses, structured.region)
        } else {
            structured.region
        };

        let (mut body, temps) = crate::body::emit::emit(self, region);
        // A function that falls off its end returns `undefined`, which is what a bare `return`
        // returns too, so the last one says nothing. A source map marker prints nothing either, so
        // it does not count as something following the `return`.
        if let Some(last) = body.iter().rposition(|stmt| !matches!(stmt, Stmt::Loc(_)))
            && matches!(body[last], Stmt::Return(None)) {
                body.truncate(last);
            }
        Some((body, temps))
    }

    /// The edge a terminator takes: which block control goes to, or how the function ends.
    ///
    /// An edge into a block that is not in the graph can only be an edge into a cleanup block,
    /// which nothing but unwinding reaches. It becomes the same throw an unwind does rather than a
    /// jump to nowhere.
    pub(super) fn terminator_term(
        &self,
        terminator: &Terminator<'tcx>,
        blocks: &Blocks,
    ) -> Term<Scrutinee<'tcx>> {
        self.span.set(terminator.source_info.span);
        let goto = |target: BasicBlock| match blocks.id(target) {
            Some(id) => Term::Goto(id),
            None => Term::Throw,
        };
        match &terminator.kind {
            TerminatorKind::Goto { target, loop_hint_attrs: _ }
            | TerminatorKind::Drop { target, .. }
            | TerminatorKind::Assert { target, .. } => goto(*target),
            TerminatorKind::FalseEdge { real_target, .. }
            | TerminatorKind::FalseUnwind { real_target, .. } => goto(*real_target),
            // A call that does not come back ends the block. Control reaching the code after it
            // means the callee returned when its type says it cannot.
            TerminatorKind::Call { target: Some(target), .. } => goto(*target),
            TerminatorKind::Call { target: None, .. } => Term::Unreachable,
            TerminatorKind::Return => Term::Return,
            TerminatorKind::SwitchInt { discr, targets } => self.switch_term(discr, targets, blocks),
            TerminatorKind::UnwindResume | TerminatorKind::UnwindTerminate(_) => Term::Throw,
            // `Unreachable`, and every terminator the backend does not know: the statements above
            // have already aborted, so nothing can follow.
            _ => Term::Unreachable,
        }
    }

    /// The edge of a `SwitchInt`.
    ///
    /// A `bool` discriminant branches rather than switches — MIR lists the `false` arm as value 0
    /// and JavaScript's `switch` would compare it with `===` — and everything else becomes a
    /// multi way branch whose case values are biased for the structurizer (see `body::cfg`).
    pub(super) fn switch_term(
        &self,
        discr: &mir::Operand<'tcx>,
        targets: &SwitchTargets,
        blocks: &Blocks,
    ) -> Term<Scrutinee<'tcx>> {
        let ty = self.operand_ty(discr);
        let tag_enum = self.tag_discrs.of_operand(discr);
        let on = Scrutinee {
            value: self.codegen_operand(discr),
            ty: cfg::ScrutTy { ty, tag_enum },
        };

        if matches!(ty.kind(), ty::Bool) {
            let target_for = |wanted: u128| {
                targets
                    .iter()
                    .find(|(value, _)| *value == wanted)
                    .map_or(targets.otherwise(), |(_, target)| target)
            };
            return match (blocks.id(target_for(1)), blocks.id(target_for(0))) {
                (Some(then_), Some(else_)) => Term::Cond { on, then_, else_ },
                _ => Term::Throw,
            };
        }

        let mut cases = Vec::with_capacity(targets.iter().len());
        for (value, target) in targets.iter() {
            let Some(id) = blocks.id(target) else { return Term::Throw };
            cases.push((cfg::encode(self.tcx, ty, value), id));
        }
        match blocks.id(targets.otherwise()) {
            Some(default) => Term::Switch { on, cases, default },
            None => Term::Throw,
        }
    }
}
