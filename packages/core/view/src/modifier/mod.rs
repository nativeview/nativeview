//! Composable node [`Modifier`]s: [`AnyModifier`], [`ModifierList`], [`WhenModifier`],
//! [`WhenTableModifier`], escape hatches ([`table_fn`], [`table_effect`], [`table_cleanup`]),
//! ARIA ([`AriaProps`], [`merge_aria_ids`]), drag, and scroll modifiers.

mod aria;
mod drag_scroll;
mod scroll_memory;
mod visibility;

use core::marker::PhantomData;
use core::panic::Location;

use nativeview_reactive::{
    ChildPlace, ScopeId, create_effect_with_payload_in_scope, current_scope_id, in_scope,
    on_node_cleanup_in_scope, untrack,
};
use nativeview_store::{NodeId, NvTable, TableValue, Transaction};
use nativeview_tables::tables::Interaction;
use smallvec::SmallVec;

use crate::context::{MountCx, with_mount_cx};
use crate::prop::{IntoProp, Prop};

pub use aria::{AriaProps, merge_aria_ids};
pub use drag_scroll::{DragProps, ScrollProps};
pub use scroll_memory::{ScrollMemory, ScrollPlace, ScrollPosition};
pub use visibility::{OnVisibleModifier, on_visible, on_visible_with};

/// Attaches word tables, reactive bindings, listeners, or side-table metadata onto a mounted
/// [`NodeId`].
pub trait Modifier: Sized {
    /// Compile-time staticity witness (`true` only when this modifier attaches purely static
    /// table data with zero event listeners, refs, or reactive effects).
    const IS_STATIC: bool = false;

    /// Applies this modifier to `node` inside `cx`.
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId);
}

type ApplyModFn = Box<dyn FnOnce(&mut MountCx<'_>, NodeId)>;

/// Type-erased [`Modifier`].
pub struct AnyModifier {
    apply_fn: ApplyModFn,
}

impl AnyModifier {
    /// Boxes any `'static` [`Modifier`] into a type-erased [`AnyModifier`].
    #[inline]
    pub fn new<M: Modifier + 'static>(modifier: M) -> Self {
        Self {
            apply_fn: Box::new(move |cx, node| modifier.apply(cx, node)),
        }
    }
}

impl Modifier for AnyModifier {
    #[inline]
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        (self.apply_fn)(cx, node);
    }
}

/// Inline-first list of type-erased modifiers (`SmallVec<[AnyModifier; 2]>`) so `ui` components
/// can accept and forward `with: ModifierList` without monomorphization explosion.
#[derive(Default)]
pub struct ModifierList {
    items: SmallVec<[AnyModifier; 2]>,
}

impl ModifierList {
    /// Creates an empty [`ModifierList`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends one modifier into this list.
    #[inline]
    pub fn push<M: Modifier + 'static>(&mut self, modifier: M) {
        self.items.push(AnyModifier::new(modifier));
    }

    /// Fluent builder variant of [`Self::push`].
    #[inline]
    pub fn with<M: Modifier + 'static>(mut self, modifier: M) -> Self {
        self.push(modifier);
        self
    }

    /// Appends every modifier from `other` in order.
    #[inline]
    pub fn extend_list(&mut self, other: ModifierList) {
        self.items.extend(other.items);
    }

    /// Returns the number of modifiers stored in this list.
    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` when this list contains no modifiers.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl Modifier for ModifierList {
    #[inline]
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        for item in self.items {
            if cx.scope_is_faulted() {
                return;
            }
            item.apply(cx, node);
        }
    }
}

/// Cloneable factory producing a fresh [`ModifierList`] for every mount: the modifier analog of
/// [`crate::ChildrenFn`].
///
/// A [`ModifierList`] applies once (its modifiers own their props). A component that may mount
/// its root more than once (a control switching between its OS-native leaf and its own drawing)
/// takes a `ModifierFn` and applies a fresh list to each root it mounts. The empty default holds
/// no allocation.
#[derive(Clone, Default)]
pub struct ModifierFn {
    build: Option<std::rc::Rc<dyn Fn() -> ModifierList>>,
}

impl ModifierFn {
    /// Wraps a repeatable `Fn() -> impl Modifier` factory.
    pub fn new<M: Modifier + 'static>(build: impl Fn() -> M + 'static) -> Self {
        Self {
            build: Some(std::rc::Rc::new(move || ModifierList::new().with(build()))),
        }
    }

    /// Builds a fresh [`ModifierList`] (empty for the default factory).
    #[inline]
    pub fn call(&self) -> ModifierList {
        self.build
            .as_ref()
            .map_or_else(ModifierList::new, |build| build())
    }

    /// Returns `true` for the default factory, which never builds a modifier.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.build.is_none()
    }
}

impl<M: Modifier + 'static, F: Fn() -> M + 'static> From<F> for ModifierFn {
    #[inline]
    fn from(build: F) -> Self {
        Self::new(build)
    }
}

impl Modifier for ModifierFn {
    #[inline]
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        self.call().apply(cx, node);
    }
}

impl Modifier for &ModifierFn {
    #[inline]
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        self.call().apply(cx, node);
    }
}

impl Modifier for () {
    const IS_STATIC: bool = true;

    #[inline]
    fn apply(self, _cx: &mut MountCx<'_>, _node: NodeId) {}
}

impl<M: Modifier> Modifier for Option<M> {
    const IS_STATIC: bool = M::IS_STATIC;

    #[inline]
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        if let Some(m) = self {
            m.apply(cx, node);
        }
    }
}

macro_rules! impl_modifier_tuple {
    ($(($idx:tt, $T:ident)),+ $(,)?) => {
        impl<$($T: Modifier),+> Modifier for ($($T,)+) {
            const IS_STATIC: bool = $($T::IS_STATIC)&&+;

            #[inline]
            fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
                $(
                    if cx.scope_is_faulted() {
                        return;
                    }
                    self.$idx.apply(cx, node);
                )+
            }
        }
    };
}

impl_modifier_tuple!((0, M0));
impl_modifier_tuple!((0, M0), (1, M1));
impl_modifier_tuple!((0, M0), (1, M1), (2, M2));
impl_modifier_tuple!((0, M0), (1, M1), (2, M2), (3, M3));
impl_modifier_tuple!((0, M0), (1, M1), (2, M2), (3, M3), (4, M4));
impl_modifier_tuple!((0, M0), (1, M1), (2, M2), (3, M3), (4, M4), (5, M5));
impl_modifier_tuple!(
    (0, M0),
    (1, M1),
    (2, M2),
    (3, M3),
    (4, M4),
    (5, M5),
    (6, M6)
);
impl_modifier_tuple!(
    (0, M0),
    (1, M1),
    (2, M2),
    (3, M3),
    (4, M4),
    (5, M5),
    (6, M6),
    (7, M7)
);

// ===========================================================================
// Conditional Modifiers: WhenModifier & WhenTableModifier<T>
// ===========================================================================

/// Conditionally applies a [`Modifier`] inside a dedicated child `ScopeId`.
///
/// Flipping `true -> false` disposes the dedicated child scope (running every registered
/// `on_cleanup` / `on_node_cleanup` inside it). Pair with [`Self::detaching`] (or
/// [`WhenTableModifier`]) to also detach a specific `NvTable` `T` and re-attach `T::LISTENERS` if
/// `EventRegistry` still holds live listeners on `node`.
pub struct WhenModifier<Mod, F> {
    cond: Prop<bool>,
    factory: F,
    place: &'static Location<'static>,
    _marker: PhantomData<fn() -> Mod>,
}

impl<Mod: Modifier + 'static, F: Fn() -> Mod + 'static> WhenModifier<Mod, F> {
    /// Creates a conditional modifier that runs `factory` whenever `cond` becomes `true`.
    #[track_caller]
    #[inline]
    pub fn new<M>(cond: impl IntoProp<bool, M>, factory: F) -> Self {
        Self {
            cond: cond.into_prop(),
            factory,
            place: Location::caller(),
            _marker: PhantomData,
        }
    }

    /// Converts this conditional modifier into a [`WhenTableModifier<T, _, _>`] that detaches
    /// table `T` on `true -> false` and re-attaches `T::LISTENERS` if live listeners remain.
    #[inline]
    pub fn detaching<T: NvTable>(self) -> WhenTableModifier<T, Mod, F> {
        WhenTableModifier {
            cond: self.cond,
            factory: self.factory,
            place: self.place,
            _marker: PhantomData,
        }
    }
}

impl<Mod: Modifier + 'static, F: Fn() -> Mod + 'static> Modifier for WhenModifier<Mod, F> {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let node_scope = current_scope_id();
        match self.cond {
            Prop::Static(false) => {}
            Prop::Static(true) => {
                (self.factory)().apply(cx, node);
            }
            reactive_cond => {
                let place = ChildPlace::reserve_at(node_scope, self.place);
                let mut active_scope: Option<ScopeId> = None;
                let factory = self.factory;
                create_effect_with_payload_in_scope(node_scope, move |payload| {
                    let show = reactive_cond.get();
                    if show == active_scope.is_some() {
                        return;
                    }
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            if show {
                                if !cx.tx.store().is_live(node) {
                                    return;
                                }
                                if let Some(child_scope) = place.create_scope() {
                                    active_scope = Some(child_scope);
                                    in_scope(child_scope, || {
                                        (factory)().apply(cx, node);
                                    });
                                }
                            } else if let Some(old_scope) = active_scope.take() {
                                cx.dispose_scope(old_scope);
                            }
                        });
                    });
                });
            }
        }
    }
}

/// Conditionally applies a [`Modifier`] for table `T: NvTable` inside a dedicated child `ScopeId`.
///
/// When `cond` flips `true -> false`:
/// 1. Disposes the dedicated child scope (removing any listeners registered inside it).
/// 2. Unless `node`'s own scope is already `Disposing` (or `node` is dead), detaches `T` from
///    `node` and immediately re-attaches `T::LISTENERS` if `EventRegistry` still holds live
///    listeners for `T::DESC.key`!
pub struct WhenTableModifier<T: NvTable, Mod, F> {
    cond: Prop<bool>,
    factory: F,
    place: &'static Location<'static>,
    _marker: PhantomData<fn() -> (T, Mod)>,
}

impl<T: NvTable, Mod: Modifier + 'static, F: Fn() -> Mod + 'static> WhenTableModifier<T, Mod, F> {
    /// Creates a conditional modifier that runs `factory` while `cond` is `true` and detaches `T` otherwise.
    #[track_caller]
    #[inline]
    pub fn new<M>(cond: impl IntoProp<bool, M>, factory: F) -> Self {
        Self {
            cond: cond.into_prop(),
            factory,
            place: Location::caller(),
            _marker: PhantomData,
        }
    }
}

impl<T: NvTable, Mod: Modifier + 'static, F: Fn() -> Mod + 'static> Modifier
    for WhenTableModifier<T, Mod, F>
{
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let cur_scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(cur_scope);
        match self.cond {
            Prop::Static(false) => {}
            Prop::Static(true) => {
                (self.factory)().apply(cx, node);
            }
            reactive_cond => {
                let place = ChildPlace::reserve_at(cur_scope, self.place);
                let mut active_scope: Option<ScopeId> = None;
                let factory = self.factory;
                create_effect_with_payload_in_scope(cur_scope, move |payload| {
                    let show = reactive_cond.get();
                    if show == active_scope.is_some() {
                        return;
                    }
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            if show {
                                if !cx.tx.store().is_live(node) {
                                    return;
                                }
                                if let Some(child_scope) = place.create_scope() {
                                    active_scope = Some(child_scope);
                                    // Register table detach + listener resync FIRST (LIFO -> runs
                                    // AFTER any inner listener removals on `child_scope` dispose!).
                                    on_node_cleanup_in_scope(
                                        child_scope,
                                        node_scope,
                                        move |cleanup_payload, node_scope_disposing| {
                                            if node_scope_disposing {
                                                return;
                                            }
                                            let _ = with_mount_cx(cleanup_payload, |cx| {
                                                if cx.tx.store().is_live(node) {
                                                    cx.tx.detach::<T>(node);
                                                    let has_rect_obs =
                                                        cx.node_rects.has_observers(node);
                                                    cx.events
                                                        .resync_table_listeners_with_rect_observer(
                                                            &mut cx.tx,
                                                            node,
                                                            T::DESC.key,
                                                            has_rect_obs,
                                                        );
                                                }
                                            });
                                        },
                                    );
                                    in_scope(child_scope, || {
                                        (factory)().apply(cx, node);
                                    });
                                }
                            } else if let Some(old_scope) = active_scope.take() {
                                cx.dispose_scope(old_scope);
                            }
                        });
                    });
                });
            }
        }
    }
}

// ===========================================================================
// Low-Level Table Escape Hatches
// ===========================================================================

/// One-shot `NodeStore` transaction escape hatch returned by [`table_fn`].
pub struct TableFnModifier<F>(F);

impl<F: FnOnce(&mut Transaction<'_>, NodeId) + 'static> Modifier for TableFnModifier<F> {
    #[inline]
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        (self.0)(&mut cx.tx, node);
    }
}

/// Creates a one-shot [`Modifier`] writing directly to `Transaction<'_>` on mount.
#[inline]
pub fn table_fn(
    f: impl FnOnce(&mut Transaction<'_>, NodeId) + 'static,
) -> TableFnModifier<impl FnOnce(&mut Transaction<'_>, NodeId) + 'static> {
    TableFnModifier(f)
}

/// Lets the keyboard reach a node that is a control but has no focus of its own: it takes the focus
/// and its place in the tab order follows the tree.
pub fn focusable() -> impl Modifier + 'static {
    table_fn(|tx, node| {
        tx.edit::<Interaction>(node).focusable(true).tab_index(Some(0));
    })
}

/// Reactive `NodeStore` transaction escape hatch returned by [`table_effect`].
pub struct TableEffectModifier<T: 'static, F> {
    prop: Prop<T>,
    apply: F,
}

impl<T: Clone + 'static, F: FnMut(&mut Transaction<'_>, NodeId, &T) + 'static> Modifier
    for TableEffectModifier<T, F>
{
    fn apply(mut self, cx: &mut MountCx<'_>, node: NodeId) {
        match self.prop {
            Prop::Static(val) => {
                (self.apply)(&mut cx.tx, node, &val);
            }
            reactive_prop => {
                let scope = current_scope_id();
                let mut f = self.apply;
                create_effect_with_payload_in_scope(scope, move |payload| {
                    // Release any signal borrow BEFORE invoking `f` so `f` may safely write back
                    // to the source signal without hitting `BorrowConflict` / `BorrowMutError`.
                    let val = reactive_prop.get();
                    let _ = with_mount_cx(payload, |cx| {
                        if cx.tx.store().is_live(node) {
                            f(&mut cx.tx, node, &val);
                        }
                    });
                });
            }
        }
    }
}

/// Creates a reactive [`Modifier`] running `f(&mut tx, node, &val)` once (when static) or
/// whenever `prop` changes (when reactive), releasing signal borrows before invoking `f`.
#[inline]
pub fn table_effect<T: Clone + 'static, M>(
    prop: impl IntoProp<T, M>,
    f: impl FnMut(&mut Transaction<'_>, NodeId, &T) + 'static,
) -> TableEffectModifier<T, impl FnMut(&mut Transaction<'_>, NodeId, &T) + 'static> {
    TableEffectModifier {
        prop: prop.into_prop(),
        apply: f,
    }
}

/// Writes a generated `<Table>Value` (static or reactive) onto the node: [`table_effect`] over
/// [`TableValue::write`], so equal values never rewrite the row.
#[inline]
pub fn table_value<V: TableValue + Clone + 'static, M>(
    prop: impl IntoProp<V, M>,
) -> TableEffectModifier<V, impl FnMut(&mut Transaction<'_>, NodeId, &V) + 'static> {
    table_effect(prop, |tx, node, value: &V| value.write(tx, node))
}

/// Scope-disposal `NodeStore` cleanup modifier returned by [`table_cleanup`].
pub struct TableCleanupModifier<F>(F);

impl<F: FnOnce(&mut Transaction<'_>, NodeId) + 'static> Modifier for TableCleanupModifier<F> {
    fn apply(self, _cx: &mut MountCx<'_>, node: NodeId) {
        let scope = current_scope_id();
        let f = self.0;
        on_node_cleanup_in_scope(scope, scope, move |payload, _node_scope_disposing| {
            let _ = with_mount_cx(payload, |cx| {
                if cx.tx.store().is_live(node) {
                    f(&mut cx.tx, node);
                }
            });
        });
    }
}

/// Registers a cleanup callback receiving `(&mut Transaction<'_>, NodeId)` when the enclosing
/// scope is disposed (useful inside `.when(...)` or custom module modifiers).
#[inline]
pub fn table_cleanup(
    f: impl FnOnce(&mut Transaction<'_>, NodeId) + 'static,
) -> TableCleanupModifier<impl FnOnce(&mut Transaction<'_>, NodeId) + 'static> {
    TableCleanupModifier(f)
}
