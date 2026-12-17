//! Recognizing a `view-abi` marker call (`rcgjs.tc.` sections) and which of its arguments the
//! lowering consumes.

use super::*;

/// The `link_section` prefix every `view-abi` marker carries.
pub(super) const MARKER_PREFIX: &str = "rcgjs.tc.";

/// The marker `def_id` is, by the `link_section` it carries.
pub(super) fn marker_section(tcx: TyCtxt<'_>, def_id: DefId) -> Option<String> {
    let section = tcx.codegen_fn_attrs(def_id).link_section?;
    section.as_str().strip_prefix(MARKER_PREFIX).map(str::to_owned)
}

/// Which arguments of a marker the backend reads instead of lowering.
///
/// A payload is decoded at codegen time, a hole index is a compile time constant, a `root` names
/// an instantiation the backend is holding, a list names one it is appending to, and a signal
/// ordinal is dropped. None of them appears in the emitted JavaScript, so nothing is left to
/// consume the MIR that computed them. Everything not listed here is an ordinary operand and is
/// lowered normally.
pub(super) fn consumed_arguments(marker: &str) -> &'static [usize] {
    match marker {
        "template" => &[0],
        "hole" | "handler" | "effect" | "component" => &[0, 1],
        "signal" | "push" => &[0],
        "pushkeyed" => &[0],
        _ => &[],
    }
}

/// Which of a body's locals exist only to carry such an argument to its marker.
///
/// `template(&DATA)` reaches MIR as `_2 = <&DATA>` and a call that moves `_2`. The call emits
/// nothing that mentions `DATA`, so lowering that assignment would leave a dead store, and a dead
/// store naming a `static` is what keeps the `static` in the program. The `&root` of every hole is
/// the same shape without the `static`.
///
/// A local is reported here only when it is assigned once, read once and never borrowed: its one
/// reader is then the marker argument that was just consumed, and its assignment has nothing left
/// to feed. The walk follows the moves and borrows an expansion writes and stops at anything else,
/// so a body this pass does not fully understand keeps every store it had.
///
/// Returns one flag per local, indexed by [`mir::Local`].
pub(crate) fn consumed_locals<'tcx>(
    tcx: TyCtxt<'tcx>,
    mir: &mir::Body<'tcx>,
    uses: &crate::body::uses::Uses,
) -> Vec<bool> {
    /// How many moves to follow, for the same reason [`FnCx::constant_value`] has a bound.
    const MAX_STEPS: usize = 8;

    let mut consumed = vec![false; mir.local_decls.len()];
    for block in mir.basic_blocks.iter() {
        let mir::TerminatorKind::Call { func, args, .. } = &block.terminator.kind else {
            continue;
        };
        let ty::FnDef(def_id, _) = func.ty(&mir.local_decls, tcx).kind() else { continue };
        let Some(marker) = marker_section(tcx, def_id) else { continue };

        for &index in consumed_arguments(&marker) {
            let Some(argument) = args.get(index) else { continue };
            let mut place = argument.node.place();
            for _ in 0..MAX_STEPS {
                let Some(local) = place.and_then(|place| place.as_local()) else { break };
                if !uses.inlinable(local) {
                    break;
                }
                consumed[local.as_usize()] = true;
                place = assigned_place(mir, local);
            }
        }
    }
    consumed
}

/// The place `local`'s one assignment reads, when that assignment is a move, copy or borrow.
///
/// Those are the three an expansion writes between a value and the marker argument it becomes.
/// Anything else ends the walk, which leaves the assignment standing.
pub(super) fn assigned_place<'tcx>(mir: &mir::Body<'tcx>, local: mir::Local) -> Option<mir::Place<'tcx>> {
    for block in mir.basic_blocks.iter() {
        for statement in &block.statements {
            let mir::StatementKind::Assign(assignment) = &statement.kind else { continue };
            let (place, rvalue) = &**assignment;
            if place.as_local() != Some(local) {
                continue;
            }
            return match rvalue {
                mir::Rvalue::Use(operand, _) => operand.place(),
                mir::Rvalue::Ref(_, _, source) | mir::Rvalue::CopyForDeref(source) => Some(*source),
                _ => None,
            };
        }
    }
    None
}

/// The operand `local`'s one assignment reads, when that assignment is a plain move or copy.
pub(super) fn assigned_operand<'tcx>(
    mir: &mir::Body<'tcx>,
    local: mir::Local,
) -> Option<mir::Operand<'tcx>> {
    for block in mir.basic_blocks.iter() {
        for statement in &block.statements {
            let mir::StatementKind::Assign(assignment) = &statement.kind else { continue };
            let (place, rvalue) = &**assignment;
            if place.as_local() != Some(local) {
                continue;
            }
            let mir::Rvalue::Use(operand, _) = rvalue else { return None };
            return Some(operand.clone());
        }
    }
    None
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// Lowers a call to one of the `view-abi` markers.
    pub(super) fn codegen_marker(
        &self,
        marker: &str,
        def_id: DefId,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let poison = |message: String| vec![jsast::expr_stmt(self.zombie(message))];
        match marker {
            "template" => self.codegen_template(args, destination),
            "hole" | "handler" | "component" => self.codegen_fill(args, false),
            "effect" => self.codegen_fill(args, true),
            "signal" => self.codegen_signal(args, destination),
            "sget" => self.codegen_signal_read(args, destination),
            "sset" => self.codegen_signal_write(args),
            "etv" => self.codegen_event_target_value(args, destination),
            "epd" => self.codegen_event_prevent_default(args),
            "content" => self.codegen_content(args, destination),
            "text" => self.codegen_text(def_id, args, destination),
            "cond" => self.codegen_cond(args, destination),
            "list" => self.codegen_list(destination),
            "push" => self.codegen_push(args),
            "pushkeyed" => self.codegen_push_keyed(def_id, args),
            "micro" => self.codegen_microtask(args),
            "settled" => self.codegen_settled(args),
            "owner" => self.codegen_owner(destination),
            "withowner" => self.codegen_with_owner(args),
            "hostval" => self.codegen_host_value(args, destination),
            other => poison(format!(
                "`{MARKER_PREFIX}{other}` is not a `view-abi` marker this backend knows"
            )),
        }
    }
}
