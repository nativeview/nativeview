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
use std::rc::Rc;

use rustc_data_structures::fx::FxHashMap;
use rustc_hir::def_id::DefId;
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
    /// The ring that each static looked at so far is in ([`crate::ring::of`]).
    pub(crate) rings: RefCell<FxHashMap<DefId, Rc<[DefId]>>>,
    /// The ring being built, if one is.
    ring: RefCell<Rc<[DefId]>>,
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
            rings: RefCell::default(),
            ring: RefCell::default(),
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

    /// How one `ty` is encoded in linear memory, by the same rules as the link-time lowerer
    /// ([`crate::ptr::elem_kind`]).
    pub(crate) fn elem_kind(&self, ty: Ty<'tcx>) -> Option<Expr> {
        self.kind_of(self.intern_type(ty))
    }

    fn kind_of(&self, ty: TypeId) -> Option<Expr> {
        crate::ptr::elem_kind(&self.types.borrow(), None, ty, &mut |stem, value| {
            let key = jsast::expr_to_string(&value);
            self.hoist(stem, &key, format!("{stem} of an enum"), || value)
        })
    }

    /// What an address of a `ty` has to remember to find a byte of it again.
    pub(crate) fn address_layout(&self, ty: Ty<'tcx>) -> (Option<Expr>, Option<Expr>) {
        let id = self.intern_type(ty);
        let (kind, leaves) = {
            let types = self.types.borrow();
            crate::ptr::address_layout(&types, id, &mut |ty| {
                crate::ptr::elem_kind(&types, None, ty, &mut |_, value| value)
            })
        };
        let leaves = leaves.map(|leaves| {
            let key = jsast::expr_to_string(&leaves);
            self.hoist_always("leaves", &key, "leaves of an address".to_owned(), || leaves)
        });
        (kind, leaves)
    }

    /// Where a pointer to a `from` leads if it is taken for one to a `to` ([`crate::ptr::reproject`]).
    pub(crate) fn reproject(
        &self,
        from: Ty<'tcx>,
        to: Ty<'tcx>,
    ) -> Option<crate::ptr::Reprojected> {
        let (from, to) = (self.intern_type(from), self.intern_type(to));
        let types = self.types.borrow();
        let found = crate::ptr::reproject(&types, from, to, &mut |ty| self.kind_of(ty))?;
        Some(found.shared(|stem, value| {
            let key = jsast::expr_to_string(&value);
            self.hoist(stem, &key, format!("{stem} of a struct"), || value)
        }))
    }

    /// What it asks for that a `from` is taken for a `to` ([`crate::ptr::behind_pointers`]).
    pub(crate) fn behind_pointers(&self, from: Ty<'tcx>, to: Ty<'tcx>) -> Vec<crate::ir::ByteSeed> {
        let (from, to) = (self.intern_type(from), self.intern_type(to));
        crate::ptr::behind_pointers(&self.types.borrow(), from, to, &mut |ty| self.kind_of(ty))
    }

    /// Whether both are structs, and their fields have different names.
    pub(crate) fn are_named_apart(&self, a: Ty<'tcx>, b: Ty<'tcx>) -> bool {
        let (a, b) = (self.intern_type(a), self.intern_type(b));
        crate::ptr::are_named_apart(&self.types.borrow(), a, b)
    }

    /// A copy of `value`, a `ty`, that shares nothing with it ([`crate::copy`]).
    pub(crate) fn copy(&self, ty: Ty<'tcx>, value: Expr) -> Expr {
        let mut needed = Vec::new();
        let id = self.intern_type(ty);
        let copy = crate::copy::copy(&self.types.borrow(), id, value, &mut needed);
        self.declare_copies(needed);
        copy
    }

    /// The function that copies a `ty`, unless reading one is enough.
    pub(crate) fn copy_fn(&self, ty: Ty<'tcx>) -> Option<Expr> {
        let mut needed = Vec::new();
        let id = self.intern_type(ty);
        let function = crate::copy::function(&self.types.borrow(), id, &mut needed);
        self.declare_copies(needed);
        function
    }

    fn declare_copies(&self, mut needed: Vec<TypeId>) {
        while let Some(ty) = needed.pop() {
            let name = crate::copy::name(ty);
            self.intern(name.clone(), || {
                let decl = crate::copy::declare(&self.types.borrow(), ty, &mut needed);
                let path = name.as_str().to_owned();
                JsItem::new(name, ItemKind::Fn, decl, Vec::new(), Linkage::internal(), path)
            });
        }
    }

    /// What the static `def_id` is called: its binding, or in a ring that is being built its place.
    pub(crate) fn static_binding(&self, def_id: DefId) -> Expr {
        match self.ring.borrow().iter().position(|&member| member == def_id) {
            Some(index) => crate::ring::member(index),
            None => jsast::id(self.namer.static_name(def_id).into_string()),
        }
    }

    /// What `build` makes of the constants in `ring`.
    pub(crate) fn in_ring<T>(&self, ring: &Rc<[DefId]>, build: impl FnOnce() -> T) -> T {
        let around = self.ring.replace(Rc::clone(ring));
        let built = build();
        self.ring.replace(around);
        built
    }

    /// The pointer to the `pointee` at byte `offset` of the static `def_id`
    /// ([`crate::ptr::place_in_static`]).
    pub(crate) fn place_in_static(
        &self,
        def_id: DefId,
        offset: u64,
        pointee: Ty<'tcx>,
        is_raw: bool,
    ) -> Option<Expr> {
        let of = self.intern_type(crate::constant::static_type(self.tcx, def_id));
        let pointee = self.intern_type(pointee);
        let binding = self.static_binding(def_id);
        crate::ptr::place_in_static(&self.types.borrow(), binding, of, offset, pointee, is_raw)
    }

    /// The array behind a slice of `elem`s at byte `offset` of the static `def_id`, and the offset in
    /// that ([`crate::ptr::array_in_static`]).
    pub(crate) fn array_in_static(&self, def_id: DefId, offset: u64, elem: Ty<'tcx>) -> (Expr, u64) {
        let of = self.intern_type(crate::constant::static_type(self.tcx, def_id));
        let elem = self.intern_type(elem);
        let binding = self.static_binding(def_id);
        crate::ptr::array_in_static(&self.types.borrow(), binding, of, offset, elem)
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
