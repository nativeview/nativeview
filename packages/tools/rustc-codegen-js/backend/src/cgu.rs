//! Per codegen unit state shared by every function lowered into it.
//!
//! A `CguCx` is the context above [`crate::base::FnCx`]: it owns the [`Namer`], and it is the sink
//! for items that are *discovered* during lowering rather than listed by the codegen unit — a
//! vtable interned the first time some `ty as dyn Trait` coercion needs it, say. Those items are
//! collected here and appended to the unit's item list once every mono item has been walked.
//!
//! Everything on it is `&self`: `FnCx` is `&self` throughout (some sixty call sites), so a `&mut`
//! path from a lowering method up to the unit would mean rewriting all of them. Interior
//! mutability is confined to the two sinks below.

use std::cell::RefCell;
use std::collections::BTreeSet;

use rustc_middle::ty::{Ty, TyCtxt};

use crate::ir::{TypeId, TypeTable};
use crate::item::{ItemKind, JsItem, JsName, Linkage};
use crate::jsast::{self, Expr};
use crate::naming::Namer;
use crate::opts::Opts;

pub(crate) struct CguCx<'tcx> {
    pub(crate) tcx: TyCtxt<'tcx>,
    pub(crate) namer: Namer<'tcx>,
    /// Read by the lowering milestones that the flags in `opts.rs` are there for.
    pub(crate) opts: &'static Opts,
    /// Items discovered while lowering, appended to the unit after the mono item walk.
    extra: RefCell<Vec<JsItem>>,
    /// The names already emitted into this unit, so an interned item is built exactly once.
    emitted: RefCell<BTreeSet<JsName>>,
    /// Monomorphic types and layouts interned during this unit's lowering.
    types: RefCell<TypeTable>,
}

impl<'tcx> CguCx<'tcx> {
    pub(crate) fn new(tcx: TyCtxt<'tcx>, opts: &'static Opts) -> CguCx<'tcx> {
        CguCx {
            tcx,
            namer: Namer::new(tcx, opts.names),
            opts,
            extra: RefCell::new(Vec::new()),
            emitted: RefCell::new(BTreeSet::new()),
            types: RefCell::new(TypeTable::default()),
        }
    }

    /// Interns `ty` (and its structural dependencies) into this unit's [`TypeTable`].
    pub(crate) fn intern_type(&self, ty: Ty<'tcx>) -> TypeId {
        crate::ir::extract::intern_type(self.tcx, &mut self.types.borrow_mut(), ty)
    }

    /// Use the same monomorphic field offsets and wrapper rules as the link-time lowerer.
    pub(crate) fn dst_layout(&self, ty: Ty<'tcx>) -> Option<crate::ptr::DstLayout> {
        let id = self.intern_type(ty);
        crate::ptr::DstLayout::get(&self.types.borrow(), id)
    }

    /// Takes the unit's interned [`TypeTable`].
    pub(crate) fn take_types(&self) -> TypeTable {
        std::mem::take(&mut self.types.borrow_mut())
    }

    /// Records that `name` has an item in this unit. Returns `false` if it already had one.
    pub(crate) fn claim(&self, name: &JsName) -> bool {
        self.emitted.borrow_mut().insert(name.clone())
    }

    /// Builds the item named `name` if this unit does not have it yet.
    ///
    /// The name is the interning key: two coercions to the same `dyn Trait` from the same type
    /// name the same vtable, so the second one costs nothing.
    pub(crate) fn intern(&self, name: JsName, build: impl FnOnce() -> JsItem) {
        if self.claim(&name) {
            let item = build();
            debug_assert_eq!(item.name, name, "`intern` built an item under a different name");
            self.extra.borrow_mut().push(item);
        }
    }

    /// Hoists a value the program repeats into a module level `const`, and names it.
    ///
    /// The same value is emitted once per program however many times it is written: `key` is the
    /// interning key, and it goes through [`Namer::synthetic_name`], whose hash is stable across
    /// crates and compilations. Two crates that hoist the same value therefore produce items with
    /// the same name *and* the same text, which is exactly the shape the duplicate check in
    /// `link/` drops silently. Nothing has to record the edge from a use to the constant either:
    /// the use is the constant's identifier, so `JsItem::new` picks it up as an outgoing reference
    /// and the reachability pass keeps it alive — and drops it when the last user goes.
    ///
    /// `key` must describe the *value*, never a `def_path_str` (see the note in `naming.rs`), or
    /// two crates would disagree about the name.
    ///
    /// With `-Cllvm-args=js-hoist-consts=off` the value is returned inline instead, which is what
    /// makes a size or behaviour change from this bisectable.
    pub(crate) fn hoist(
        &self,
        prefix: &str,
        key: &str,
        debug_path: String,
        value: impl FnOnce() -> Expr,
    ) -> Expr {
        if !self.opts.hoist_consts {
            return value();
        }
        self.hoist_always(prefix, key, debug_path, value)
    }

    /// Unconditionally hoists a shared constant into a module-level `const` item and returns its
    /// identifier (used for the single shared stripped panic `Location` constant).
    pub(crate) fn hoist_always(
        &self,
        prefix: &str,
        key: &str,
        debug_path: String,
        value: impl FnOnce() -> Expr,
    ) -> Expr {
        let name = self.namer.synthetic_name(prefix, key);
        self.intern(name.clone(), || {
            JsItem::new(
                name.clone(),
                ItemKind::Const,
                jsast::const_(name.as_str(), value()),
                Vec::new(),
                Linkage::internal(),
                debug_path,
            )
        });
        jsast::id(name.into_string())
    }

    /// Takes the discovered items.
    pub(crate) fn take_extra(&self) -> Vec<JsItem> {
        std::mem::take(&mut self.extra.borrow_mut())
    }
}
