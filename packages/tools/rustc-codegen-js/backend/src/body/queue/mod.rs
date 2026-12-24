//! The expression queue: assignments that move to the place that reads them.
//!
//! A MIR body is three-address code, so the lowering emits one statement per operation and a
//! local to carry each intermediate result:
//!
//! ```js
//! _2 = _1.w;
//! _3 = _1.h;
//! _0 = Math.imul(_2, _3) | 0;
//! return _0;
//! ```
//!
//! Most of those locals are written once and read once. This pass walks the region tree between
//! the structurizer and `body/emit.rs` and, instead of emitting such an assignment, *queues* it: the
//! expression is held back and substituted at the one place that reads it. What comes out is the
//! expression the source wrote:
//!
//! ```js
//! return Math.imul(_1.w, _1.h) | 0;
//! ```
//!
//! The model is `js_of_ocaml`'s (`compiler/lib/generate.ml`, module `Q`). Two things make it
//! simpler here: MIR tells us exactly which locals are single-assignment (`body/uses.rs`), where
//! js_of_ocaml has to infer it, and the region tree hands us straight-line runs already delimited.
//!
//! # What may move, and how far
//!
//! Substituting an assignment into a later expression moves its evaluation *later*; flushing a
//! held-back assignment emits it just before the statement that forced the flush, which also only
//! moves it later. Nothing in this pass ever moves an expression earlier, so the whole
//! correctness argument is about what an expression may be moved past. That is the purity ladder:
//!
//! * **Const** — literals, arithmetic over them, and reads of locals `body/uses.rs` calls immutable.
//!   Depends on nothing that can change and changes nothing, so it may move anywhere.
//! * **Read** — a field or element read, an accessor's `get()`, a clone. May not move past a
//!   write.
//! * **Effect** — a call, an assignment, anything opaque. May not move past a read or another
//!   effect.
//!
//! Two expressions commute when one of them is `Const`, or when both are `Read`. Everything the
//! pass does is one of those two moves, guarded by that test:
//!
//! * before emitting a statement, every queued entry that does not commute with it is flushed, in
//!   the order the entries were queued;
//! * an entry is substituted into an expression only if it commutes with everything already
//!   evaluated in that expression — substituting into the second operand of `a.x + _5` moves
//!   `a.x` in front of whatever `_5` was;
//! * an entry whose name still appears in the statement after substitution is flushed, which is
//!   what makes a declined substitution safe rather than a dangling read;
//! * an entry is flushed if the statement assigns to a variable the entry mentions;
//! * the queue is flushed completely at every region boundary, so an entry never crosses a branch,
//!   a loop header or a jump.
//!
//! A queued entry is substituted only when its name occurs *exactly once* in the statement. One
//! MIR use can lower to several mentions of the local (`&mut xs[i]` names its base twice), and
//! duplicating an expression that has effects — or that is merely expensive — is not a rewrite
//! this pass is allowed to make.
//!
//! # Destination passing
//!
//! `_0` is neither inlinable (a `return` reads it) nor droppable, so the last assignment before a
//! `Flow::Return` is handled here directly: `_0 = e; return _0;` becomes `return e;`. A
//! function whose return type is zero sized returns nothing at all — `_0` is dead in the sense
//! `body/uses.rs` means it, its assignments lose their target, and the `return` loses its value.
//!
//! `Flow::Return` cannot carry an expression, so a return is lowered here into a
//! `Flow::Block` holding the finished statement; `body/emit.rs` passes block statements through
//! untouched. Every return in the tree is rewritten this way, so `body/emit.rs`'s own `Flow::Return`
//! arm only ever runs with the queue turned off.
//!
//! # Declarations
//!
//! Nothing here declares anything. `base/` builds the prelude *after* this pass has run, from
//! the names the finished body still mentions, so an inlined temporary and an eliminated `_0`
//! simply never appear in it.

use std::collections::{HashMap, HashSet};

use nativeview_structurizer::{Flow, Scrut};

use crate::base::FnCx;
use crate::body::cfg::JsFlow;
use crate::body::uses::Uses;
use crate::jsast::{self, ArrowBody, BinOp, Expr, Stmt};
use crate::value;

mod pass;
mod purity;
mod subst;
#[cfg(test)]
mod tests;
mod walk;

use purity::*;
use subst::*;
use walk::*;

/// How freely an expression may be moved. See the module documentation.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Purity {
    /// Depends on nothing that can change, changes nothing.
    Const,
    /// Reads memory that something else could write.
    Read,
    /// Writes, calls, or anything the pass cannot see into.
    Effect,
}

/// Whether evaluating `a` and `b` in either order gives the same result.
fn commutes(a: Purity, b: Purity) -> bool {
    a == Purity::Const || b == Purity::Const || (a == Purity::Read && b == Purity::Read)
}

/// The globals the runtime provides, whose members are constants rather than mutable state.
///
/// A Rust item can never be named one of these: every name the backend invents for an item
/// carries a `$`-separated path and a hash suffix (`naming.rs`).
const PURE_GLOBALS: &[&str] = &["Math", "BigInt", "Number", "Object", "Array", "String", "__rt"];

/// An assignment held back from the output, waiting for the expression that reads it.
struct Entry {
    name: String,
    value: Expr,
    purity: Purity,
}

/// Accesses the JavaScript expression carried by a branching scrutinee.
pub(crate) trait ScrutExpr {
    fn expr(&self) -> &Expr;
    fn expr_mut(&mut self) -> &mut Expr;
}

/// Configuration for running the expression queue on a link-time hybrid `Flow` tree.
pub(crate) struct IrQueueConfig {
    pub(crate) immutable: HashSet<String>,
    pub(crate) inlinable: HashSet<String>,
    pub(crate) dead: HashSet<String>,
    pub(crate) ret: String,
    pub(crate) ret_read: Expr,
    pub(crate) ret_boxed: bool,
    pub(crate) unit_return: bool,
    pub(crate) rewrite_return: bool,
}

/// Runs the pass over one Object-model function's region tree.
pub(crate) fn run<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    uses: &Uses,
    region: JsFlow<'tcx>,
) -> JsFlow<'tcx> {
    let mut reads = HashMap::new();
    count_reads(&region, &mut reads);
    Queuer::from_mir(fx, uses, reads).region(region, true)
}

/// Runs the pass over one hybrid-lowered function's region tree.
pub(crate) fn run_ir<C: ScrutExpr>(
    config: IrQueueConfig,
    region: Flow<Vec<Stmt>, C>,
) -> Flow<Vec<Stmt>, C> {
    let mut reads = HashMap::new();
    count_reads(&region, &mut reads);
    Queuer::from_ir(config, reads).region(region, true)
}

/// Counts reads and writes of every identifier across a `Flow` tree (for hybrid `IrQueueConfig`).
pub(crate) fn analyze_flow_uses<C: ScrutExpr>(
    region: &Flow<Vec<Stmt>, C>,
) -> (HashMap<String, usize>, HashMap<String, usize>, HashMap<String, usize>) {
    let mut reads = HashMap::new();
    let mut bare_assigns = HashMap::new();
    let mut total_writes = HashMap::new();
    count_reads(region, &mut reads);
    count_writes(region, &mut bare_assigns, &mut total_writes);
    (reads, bare_assigns, total_writes)
}

fn count_writes<C: ScrutExpr>(
    region: &Flow<Vec<Stmt>, C>,
    bare_assigns: &mut HashMap<String, usize>,
    total_writes: &mut HashMap<String, usize>,
) {
    let mut bump_total = |name: &str| {
        *total_writes.entry(name.to_owned()).or_insert(0) += 1;
    };
    match region {
        Flow::Seq(children) => {
            for child in children {
                count_writes(child, bare_assigns, total_writes);
            }
        }
        Flow::Block(stmts) => {
            for stmt in stmts {
                if let Stmt::Expr(Expr::Assign(target, value)) = stmt
                    && let Expr::Ident(name) = &**target
                {
                    *bare_assigns.entry(name.clone()).or_insert(0) += 1;
                    bump_total(name);
                    let mut nested = Vec::new();
                    collect_assigned(value, &mut nested);
                    for n in nested {
                        bump_total(&n);
                    }
                    continue;
                }
                match stmt {
                    Stmt::Let(name, _) | Stmt::Const(name, _) => bump_total(name),
                    Stmt::Lets(decls) => {
                        for (name, _) in decls {
                            bump_total(name);
                        }
                    }
                    _ => {}
                }
                let mut writes = Vec::new();
                assigned_roots(stmt, &mut writes);
                for n in writes {
                    bump_total(&n);
                }
            }
        }
        Flow::LetTmp { tmp, value } => {
            bump_total(&crate::body::emit::tmp_name(*tmp));
            let mut nested = Vec::new();
            collect_assigned(value.expr(), &mut nested);
            for n in nested {
                bump_total(&n);
            }
        }
        Flow::SetSel(tmp, _) => {
            bump_total(&crate::body::emit::tmp_name(*tmp));
        }
        Flow::If { scrut, then_, else_, .. } => {
            if let Scrut::Payload(s) = scrut {
                let mut nested = Vec::new();
                collect_assigned(s.expr(), &mut nested);
                for n in nested {
                    bump_total(&n);
                }
            }
            count_writes(then_, bare_assigns, total_writes);
            count_writes(else_, bare_assigns, total_writes);
        }
        Flow::Switch { scrut, arms, default, .. } => {
            if let Scrut::Payload(s) = scrut {
                let mut nested = Vec::new();
                collect_assigned(s.expr(), &mut nested);
                for n in nested {
                    bump_total(&n);
                }
            }
            for (_, body) in arms {
                count_writes(body, bare_assigns, total_writes);
            }
            count_writes(default, bare_assigns, total_writes);
        }
        Flow::Labeled { body, .. } | Flow::Loop { body, .. } => {
            count_writes(body, bare_assigns, total_writes);
        }
        Flow::Dispatch { cases, .. } => {
            for (_, body) in cases {
                count_writes(body, bare_assigns, total_writes);
            }
        }
        Flow::Break(_) | Flow::Continue(_) | Flow::Return | Flow::Unreachable | Flow::Throw => {}
    }
}

/// How often the finished JavaScript reads each name, before anything is moved.
///
/// MIR's use count answers a question about MIR, and one MIR use does not always lower to one
/// mention of the local: `&mut xs[i]` names its base twice, an intrinsic may use an argument
/// twice. Counting the emitted tree closes that gap, and closes it for every lowering rather than
/// for the ones anybody thought of — an expression is only moved to "the place that reads it" when
/// the tree really does read it in exactly one place.
fn count_reads<C: ScrutExpr>(region: &Flow<Vec<Stmt>, C>, reads: &mut HashMap<String, usize>) {
    let mut bump = |name: &str| {
        *reads.entry(name.to_string()).or_insert(0) += 1;
    };
    match region {
        Flow::Seq(children) => {
            for child in children {
                count_reads(child, reads);
            }
        }
        Flow::Block(stmts) => {
            for stmt in stmts {
                each_ident_stmt(stmt, &mut bump);
            }
        }
        Flow::LetTmp { value, .. } => each_ident(value.expr(), &mut bump),
        Flow::If { scrut, then_, else_, .. } => {
            count_scrut(scrut, reads);
            count_reads(then_, reads);
            count_reads(else_, reads);
        }
        Flow::Switch { scrut, arms, default, .. } => {
            count_scrut(scrut, reads);
            for (_, body) in arms {
                count_reads(body, reads);
            }
            count_reads(default, reads);
        }
        Flow::Labeled { body, .. } | Flow::Loop { body, .. } => count_reads(body, reads),
        Flow::Dispatch { cases, .. } => {
            for (_, body) in cases {
                count_reads(body, reads);
            }
        }
        Flow::SetSel(..)
        | Flow::Break(_)
        | Flow::Continue(_)
        | Flow::Return
        | Flow::Unreachable
        | Flow::Throw => {}
    }
}

fn count_scrut<C: ScrutExpr>(scrut: &Scrut<C>, reads: &mut HashMap<String, usize>) {
    if let Scrut::Payload(scrutinee) = scrut {
        each_ident(scrutinee.expr(), &mut |name| {
            *reads.entry(name.to_string()).or_insert(0) += 1;
        });
    }
}

struct Queuer {
    /// Names whose single assignment may be queued and substituted at their single read.
    inlinable: HashSet<String>,
    /// Names whose assignments may be dropped (keeping side effects) when read zero times.
    dead: HashSet<String>,
    /// Names assigned once at top level that `js-scoped-lets` may declare with `const`.
    constant: HashSet<String>,
    /// Names whose value cannot change: reading one is `Purity::Const`.
    immutable: HashSet<String>,
    /// The name of the return place.
    ret: String,
    /// How the return place is read: the bare name, or `_0[0]` where it is boxed (`base/`).
    ret_read: Expr,
    /// Whether the return place is boxed, which turns destination passing off for it: the box may
    /// still be named by a slot the body handed out, so the store into it has to stay.
    ret_boxed: bool,
    /// Whether the function returns a zero sized value, and so returns nothing.
    unit_return: bool,
    /// Whether `Flow::Return` is rewritten here into `Stmt::Return` (false for hybrid `$sp` frames).
    rewrite_return: bool,
    /// How often the emitted tree reads each name. See [`count_reads`].
    reads: HashMap<String, usize>,
    /// Whether `js-scoped-lets` asked for declarations at the assignment rather than the prelude.
    scoped: bool,
}

impl Queuer {
    fn from_mir<'tcx>(
        fx: &FnCx<'_, 'tcx>,
        uses: &Uses,
        reads: HashMap<String, usize>,
    ) -> Queuer {
        let return_ty = fx.monomorphize(fx.mir.return_ty());
        let unit_return = value::is_zst(fx.tcx, return_ty);
        let mut inlinable = HashSet::new();
        let mut dead = HashSet::new();
        let mut constant = HashSet::new();
        let mut immutable = HashSet::new();
        for local in fx.mir.local_decls.indices() {
            let name = fx.local_name(local);
            if uses.immutable(local) {
                immutable.insert(name.clone());
            }
            if uses.inlinable(local) {
                inlinable.insert(name.clone());
            }
            if uses.dead(local, unit_return) {
                dead.insert(name.clone());
            }
            if uses.constant(local) {
                constant.insert(name);
            }
        }
        Queuer {
            inlinable,
            dead,
            constant,
            immutable,
            ret: fx.local_name(rustc_middle::mir::RETURN_PLACE),
            ret_read: fx.local_expr(rustc_middle::mir::RETURN_PLACE),
            ret_boxed: fx.is_boxed(rustc_middle::mir::RETURN_PLACE),
            unit_return,
            rewrite_return: true,
            reads,
            scoped: crate::opts::get().scoped_lets,
        }
    }

    fn from_ir(config: IrQueueConfig, reads: HashMap<String, usize>) -> Queuer {
        Queuer {
            inlinable: config.inlinable,
            dead: config.dead,
            constant: HashSet::new(),
            immutable: config.immutable,
            ret: config.ret,
            ret_read: config.ret_read,
            ret_boxed: config.ret_boxed,
            unit_return: config.unit_return,
            rewrite_return: config.rewrite_return,
            reads,
            scoped: false,
        }
    }

    /// How often the emitted tree reads `name`.
    fn reads(&self, name: &str) -> usize {
        self.reads.get(name).copied().unwrap_or(0)
    }
}

// ---------------------------------------------------------------------------
// Purity
// ---------------------------------------------------------------------------
