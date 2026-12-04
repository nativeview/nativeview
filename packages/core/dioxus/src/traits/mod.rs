//! Dioxus 0.7 ergonomics for the Unified Extensible Environment & `TraitKey` System.
//!
//! Provides:
//! - [`ReactiveTraitStore`] & [`TraitProvider`] / [`use_provide_trait_store`] for host-driven
//!   breakpoint-only reactivity (1px resizes within a [`SizeClass`] never trigger re-renders).
//! - [`TraitScope`] for lexical subtree overrides with automatic shadowing and restoration.
//! - [`use_trait`] subscribing strictly to the single trait `K` read.
//! - [`use_environment`] returning the effective [`TraitEnvironment`] at the current tree position.
//! - [`PlatformOnly`] and [`TraitSwitch`] ergonomic conditional rendering components.

use std::any::TypeId;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use nativeview_abi::hash::HashMap;

use dioxus_core::{
    current_scope_id, provide_context, try_consume_context, use_hook, Element, ReactiveContext,
    ScopeId, SubscriberList, VNode,
};
use crate::rsx;
use dioxus_core_macro::{component, Props};
use dioxus_signals::{ReadableExt, Signal, WritableExt};

pub mod window;

pub use nativeview_interop::traits::{
    effective_bottom_inset, keyboard_insets_from_visual_viewport, BuiltinTraitSlot, BuiltinTraits,
    CanHover, ColorScheme, ContainerSize, HasHardwareKeyboard, HighContrast, HostToolkit,
    KeyboardInsetFlags, KeyboardInsets, Locale, PlatformOs, PointerKind, ViewportOrientation,
    ReducedMotion, SafeAreaInsets, ScaleFactor, SizeClass, TextScale, TraitEnvironment, TraitKey,
    TraitOverrides, TraitResolver, TraitStore, UiDensity, VerticalSizeClass, ViewportChangeMask,
    BUILTIN_TRAIT_COUNT, VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX,
};

/// Reusable zero-allocation subscriber list for a single trait slot. Avoids `dioxus-signals`'s
/// `std::mem::take(&mut HashSet)` + `.extend()` heap reallocation on every `Signal::set`.
struct TraitSubscriberList {
    subs: Mutex<Vec<ReactiveContext>>,
}

impl TraitSubscriberList {
    fn new() -> Self {
        Self {
            subs: Mutex::new(Vec::new()),
        }
    }

    fn collect_into(&self, out: &mut Vec<ReactiveContext>) {
        let guard = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        for &ctx in guard.iter() {
            if !out.contains(&ctx) {
                out.push(ctx);
            }
        }
    }
}

impl SubscriberList for TraitSubscriberList {
    fn add(&self, subscriber: ReactiveContext) {
        let mut guard = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.contains(&subscriber) {
            guard.push(subscriber);
        }
    }

    fn remove(&self, subscriber: &ReactiveContext) {
        let mut guard = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|c| c == subscriber) {
            guard.swap_remove(pos);
        }
    }

    fn visit(&self, f: &mut dyn FnMut(&ReactiveContext)) {
        let guard = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        for ctx in guard.iter() {
            f(ctx);
        }
    }
}

struct ReactiveStoreInner {
    store: TraitStore,
    builtin_subs: [Option<Arc<TraitSubscriberList>>; BUILTIN_TRAIT_COUNT],
    custom_subs: HashMap<TypeId, Arc<TraitSubscriberList>>,
    any_subs: Option<Arc<TraitSubscriberList>>,
    notify_scratch: Vec<ReactiveContext>,
    prune_scratch: Vec<Arc<TraitSubscriberList>>,
}

/// Dioxus-reactive handle wrapping [`TraitStore`] with per-trait subscriber lists.
///
/// Updating a trait notifies ONLY subscribers of that single trait (plus `use_environment`
/// readers), so components reading unrelated traits (or reading `SizeClass`/`Orientation` during
/// a 1px drag inside the same breakpoint) are never marked dirty.
#[derive(Clone)]
pub struct ReactiveTraitStore {
    inner: Rc<RefCell<ReactiveStoreInner>>,
}

impl PartialEq for ReactiveTraitStore {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl ReactiveTraitStore {
    /// Creates a reactive trait store anchored to `owner_scope` (typically [`ScopeId::ROOT`] or
    /// `current_scope_id()`).
    pub fn new_in_scope(store: TraitStore, _owner_scope: ScopeId) -> Self {
        Self {
            inner: Rc::new(RefCell::new(ReactiveStoreInner {
                store,
                builtin_subs: [const { None }; BUILTIN_TRAIT_COUNT],
                custom_subs: HashMap::default(),
                any_subs: None,
                notify_scratch: Vec::new(),
                prune_scratch: Vec::new(),
            })),
        }
    }

    /// Creates a reactive trait store anchored to the current Dioxus component scope.
    pub fn new(store: TraitStore) -> Self {
        Self::new_in_scope(store, current_scope_id())
    }

    /// Creates a reactive trait store anchored to [`ScopeId::ROOT`] so host callbacks can create
    /// or update it via `vdom.in_scope(ScopeId::ROOT, || ...)`.
    pub fn new_root(store: TraitStore) -> Self {
        Self::new_in_scope(store, ScopeId::ROOT)
    }

    /// Reads trait `K` without subscribing the current component.
    #[inline]
    pub fn peek<K: TraitKey>(&self) -> K::Value {
        self.inner.borrow().store.get::<K>()
    }

    /// Returns an immutable snapshot of the current [`TraitEnvironment`] without subscribing.
    #[inline]
    pub fn peek_environment(&self) -> TraitEnvironment {
        self.inner.borrow().store.environment().clone()
    }

    /// Returns the monotonic revision counter for trait `K`.
    #[inline]
    pub fn revision<K: TraitKey>(&self) -> u64 {
        self.inner.borrow().store.revision::<K>()
    }

    /// Subscribes the currently executing Dioxus reactive context strictly to trait `K` and
    /// returns its current value.
    pub fn read_reactive<K: TraitKey>(&self) -> K::Value {
        let current_ctx = ReactiveContext::current();
        let (subs, value) = {
            let guard = self.inner.borrow();
            let val = guard.store.get::<K>();
            if current_ctx.is_none() {
                return val;
            }
            let existing = if let Some(slot) = K::BUILTIN_SLOT {
                guard.builtin_subs[slot.index()].as_ref().map(Arc::clone)
            } else {
                guard.custom_subs.get(&TypeId::of::<K>()).map(Arc::clone)
            };
            if let Some(list) = existing {
                (list, val)
            } else {
                drop(guard);
                let mut guard = self.inner.borrow_mut();
                let list = if let Some(slot) = K::BUILTIN_SLOT {
                    Arc::clone(
                        guard.builtin_subs[slot.index()]
                            .get_or_insert_with(|| Arc::new(TraitSubscriberList::new())),
                    )
                } else {
                    Arc::clone(
                        guard
                            .custom_subs
                            .entry(TypeId::of::<K>())
                            .or_insert_with(|| Arc::new(TraitSubscriberList::new())),
                    )
                };
                (list, val)
            }
        };
        if let Some(ctx) = current_ctx {
            ctx.subscribe(subs);
        }
        value
    }

    /// Subscribes the currently executing Dioxus reactive context to any environment change and
    /// returns a cloned [`TraitEnvironment`].
    pub fn read_environment_reactive(&self) -> TraitEnvironment {
        let current_ctx = ReactiveContext::current();
        let (subs, env) = {
            let guard = self.inner.borrow();
            let env = guard.store.environment().clone();
            if current_ctx.is_none() {
                return env;
            }
            if let Some(ref list) = guard.any_subs {
                (Arc::clone(list), env)
            } else {
                drop(guard);
                let mut guard = self.inner.borrow_mut();
                let list = Arc::clone(
                    guard
                        .any_subs
                        .get_or_insert_with(|| Arc::new(TraitSubscriberList::new())),
                );
                (list, env)
            }
        };
        if let Some(ctx) = current_ctx {
            ctx.subscribe(subs);
        }
        env
    }

    fn finish_notify(
        &self,
        mut scratch: Vec<ReactiveContext>,
        mut prune_lists: Vec<Arc<TraitSubscriberList>>,
    ) {
        for &ctx in &scratch {
            if !ctx.mark_dirty() {
                for list in &prune_lists {
                    list.remove(&ctx);
                }
            }
        }
        scratch.clear();
        prune_lists.clear();
        let mut guard = self.inner.borrow_mut();
        if scratch.capacity() >= guard.notify_scratch.capacity() {
            guard.notify_scratch = scratch;
        }
        if prune_lists.capacity() >= guard.prune_scratch.capacity() {
            guard.prune_scratch = prune_lists;
        }
    }

    /// Updates trait `K`, notifying ONLY subscribers of `K` (and `use_environment` listeners) iff
    /// the value actually changed. Performs zero NV-side heap allocations in steady state.
    pub fn set<K: TraitKey>(&self, value: K::Value) -> bool {
        let (scratch, prune_lists) = {
            let mut guard = self.inner.borrow_mut();
            if !guard.store.set::<K>(value) {
                return false;
            }
            let target_subs = if let Some(slot) = K::BUILTIN_SLOT {
                guard.builtin_subs[slot.index()].as_ref().map(Arc::clone)
            } else {
                guard.custom_subs.get(&TypeId::of::<K>()).map(Arc::clone)
            };
            let any_subs = guard.any_subs.as_ref().map(Arc::clone);
            if target_subs.is_none() && any_subs.is_none() {
                return true;
            }
            let mut scratch = std::mem::take(&mut guard.notify_scratch);
            scratch.clear();
            let mut prune_lists = std::mem::take(&mut guard.prune_scratch);
            prune_lists.clear();
            if let Some(list) = target_subs {
                list.collect_into(&mut scratch);
                prune_lists.push(list);
            }
            if let Some(list) = any_subs {
                list.collect_into(&mut scratch);
                prune_lists.push(list);
            }
            (scratch, prune_lists)
        };
        self.finish_notify(scratch, prune_lists);
        true
    }

    /// Updates viewport dimensions with breakpoint-only reactivity:
    /// - `SizeClass` signal fires ONLY on horizontal breakpoint crossings (`<600`, `600..1024`, `>=1024`).
    /// - `VerticalSizeClass` signal fires ONLY on vertical breakpoint crossings.
    /// - `Orientation` signal fires ONLY on `Portrait <-> Landscape` changes.
    /// - `ContainerSize` signal fires when `(width, height)` changes.
    pub fn update_viewport(&self, width: f32, height: f32) -> ViewportChangeMask {
        let (mask, scratch, prune_lists) = {
            let mut guard = self.inner.borrow_mut();
            let mask = guard.store.update_viewport(width, height);
            if !mask.any_changed() {
                return mask;
            }
            let lists = [
                mask.size_class_changed
                    .then(|| guard.builtin_subs[BuiltinTraitSlot::SizeClass.index()].clone())
                    .flatten(),
                mask.vertical_size_class_changed
                    .then(|| guard.builtin_subs[BuiltinTraitSlot::VerticalSizeClass.index()].clone())
                    .flatten(),
                mask.orientation_changed
                    .then(|| guard.builtin_subs[BuiltinTraitSlot::Orientation.index()].clone())
                    .flatten(),
                mask.container_size_changed
                    .then(|| guard.builtin_subs[BuiltinTraitSlot::ContainerSize.index()].clone())
                    .flatten(),
                guard.any_subs.clone(),
            ];
            if lists.iter().all(Option::is_none) {
                return mask;
            }
            let mut scratch = std::mem::take(&mut guard.notify_scratch);
            scratch.clear();
            let mut prune_lists = std::mem::take(&mut guard.prune_scratch);
            prune_lists.clear();
            for list in lists.into_iter().flatten() {
                list.collect_into(&mut scratch);
                prune_lists.push(list);
            }
            (mask, scratch, prune_lists)
        };
        self.finish_notify(scratch, prune_lists);
        mask
    }

    /// Applies a batch of [`TraitOverrides`] onto the store, notifying only changed traits.
    pub fn apply_overrides(&self, overrides: &TraitOverrides) {
        let (scratch, prune_lists) = {
            let mut guard = self.inner.borrow_mut();
            let (changed_builtins, changed_custom) = guard.store.apply_overrides(overrides);
            if changed_builtins == 0 && changed_custom.is_empty() {
                return;
            }
            let mut scratch = std::mem::take(&mut guard.notify_scratch);
            scratch.clear();
            let mut prune_lists = std::mem::take(&mut guard.prune_scratch);
            prune_lists.clear();
            if changed_builtins != 0 {
                for slot in BuiltinTraitSlot::ALL {
                    if (changed_builtins & slot.bit()) != 0
                        && let Some(ref list) = guard.builtin_subs[slot.index()]
                    {
                        list.collect_into(&mut scratch);
                        prune_lists.push(Arc::clone(list));
                    }
                }
            }
            for tid in changed_custom {
                if let Some(list) = guard.custom_subs.get(&tid) {
                    list.collect_into(&mut scratch);
                    prune_lists.push(Arc::clone(list));
                }
            }
            if let Some(ref list) = guard.any_subs {
                list.collect_into(&mut scratch);
                prune_lists.push(Arc::clone(list));
            }
            if prune_lists.is_empty() {
                guard.notify_scratch = scratch;
                guard.prune_scratch = prune_lists;
                return;
            }
            (scratch, prune_lists)
        };
        self.finish_notify(scratch, prune_lists);
    }
}

/// Lexical scope context stored in Dioxus context, linking an optional root [`ReactiveTraitStore`]
/// with the stack of enclosing `<TraitScope>` override signals (outermost -> innermost).
///
/// `layers` is reference-counted so every `use_trait::<K>()` read clones only an `Rc` pointer
/// (zero heap allocations even inside deeply nested `<TraitScope>` trees).
#[derive(Clone, Default)]
struct TraitScopeContext {
    root_store: Option<ReactiveTraitStore>,
    layers: Option<Rc<Vec<Signal<TraitOverrides>>>>,
}

/// Provides a live [`ReactiveTraitStore`] for the current component subtree.
pub fn use_provide_trait_store(init: impl FnOnce() -> TraitStore) -> ReactiveTraitStore {
    let ctx = use_hook(|| {
        let store = ReactiveTraitStore::new(init());
        provide_context(TraitScopeContext {
            root_store: Some(store),
            layers: None,
        })
    });
    ctx.root_store
        .expect("use_provide_trait_store always initializes root_store")
}

/// Provides an already-constructed [`ReactiveTraitStore`] for the current subtree.
pub fn use_provide_existing_trait_store(store: ReactiveTraitStore) -> ReactiveTraitStore {
    let ctx = use_hook(|| {
        provide_context(TraitScopeContext {
            root_store: Some(store),
            layers: None,
        })
    });
    ctx.root_store
        .expect("use_provide_existing_trait_store always initializes root_store")
}

/// Provides `store` directly into the current Dioxus scope (e.g. `ScopeId::ROOT` inside
/// [`crate::DioxusRuntimeApp::new`]) so [`use_trait`], [`use_environment`], and
/// [`use_trait_store`] resolve it automatically without requiring an explicit `<TraitProvider>`.
pub(crate) fn provide_root_trait_store(store: ReactiveTraitStore) {
    provide_context(TraitScopeContext {
        root_store: Some(store.clone()),
        layers: None,
    });
    provide_context(store);
}

/// Returns the active root [`ReactiveTraitStore`], if a provider is mounted in an ancestor scope.
pub fn use_trait_store() -> Option<ReactiveTraitStore> {
    try_consume_context::<TraitScopeContext>().and_then(|ctx| ctx.root_store)
}

impl TraitScopeContext {
    fn resolve_trait<K: TraitKey>(&self) -> (K::Value, bool) {
        if let Some(ref layers) = self.layers {
            for layer_sig in layers.iter().rev() {
                if let Some(val) = layer_sig.read().get::<K>() {
                    return (val, true);
                }
            }
        }
        if let Some(ref store) = self.root_store {
            return (store.read_reactive::<K>(), false);
        }
        (K::default_value(), false)
    }
}

/// Reads trait `K` together with whether it came from an enclosing `<TraitScope>` override
/// (`true`) versus the root [`ReactiveTraitStore`] or default (`false`). Zero heap allocations.
pub fn use_trait_with_source<K: TraitKey>() -> (K::Value, bool) {
    try_consume_context::<TraitScopeContext>()
        .map_or_else(|| (K::default_value(), false), |ctx| ctx.resolve_trait::<K>())
}

/// Reads trait `K` from the nearest enclosing `<TraitScope>` or root [`ReactiveTraitStore`].
///
/// Subscribes strictly to `K`'s single per-trait revision counter when inherited from the root
/// store, guaranteeing breakpoint-only reactivity and zero heap allocations per read.
pub fn use_trait<K: TraitKey>() -> K::Value {
    try_consume_context::<TraitScopeContext>()
        .map_or_else(K::default_value, |ctx| ctx.resolve_trait::<K>().0)
}

/// Returns the full effective [`TraitEnvironment`] at the current point in the component tree.
pub fn use_environment() -> TraitEnvironment {
    let Some(ctx) = try_consume_context::<TraitScopeContext>() else {
        return TraitEnvironment::default();
    };
    let mut env = match ctx.root_store {
        Some(ref store) => store.read_environment_reactive(),
        None => TraitEnvironment::default(),
    };
    if let Some(ref layers) = ctx.layers {
        for layer_sig in layers.iter() {
            let layer = layer_sig.read();
            env = layer.apply_onto(&env);
        }
    }
    env
}

/// Root provider component supplying a [`ReactiveTraitStore`] to all descendants.
#[component]
pub fn TraitProvider(store: ReactiveTraitStore, children: Element) -> Element {
    let _ = use_provide_existing_trait_store(store);
    children
}

/// Overrides one or more built-in or custom [`TraitKey`]s for `children` without mutating parent
/// or sibling scopes (SwiftUI `.environment` / Compose `CompositionLocalProvider`).
#[component]
pub fn TraitScope(overrides: TraitOverrides, children: Element) -> Element {
    let parent_ctx = try_consume_context::<TraitScopeContext>().unwrap_or_default();
    let mut layer_sig = use_hook(|| Signal::new(overrides.clone()));
    if *layer_sig.peek() != overrides {
        layer_sig.set(overrides);
    }
    let _ = use_hook(|| {
        let mut layers = parent_ctx
            .layers
            .as_deref()
            .cloned()
            .unwrap_or_default();
        layers.push(layer_sig);
        provide_context(TraitScopeContext {
            root_store: parent_ctx.root_store.clone(),
            layers: Some(Rc::new(layers)),
        })
    });
    children
}

/// Renders `children` only when the active [`PlatformOs`] and/or [`HostToolkit`] match; otherwise
/// renders `fallback` (or an empty node).
#[component]
pub fn PlatformOnly(
    #[props(default)] os: Option<PlatformOs>,
    #[props(default)] toolkit: Option<HostToolkit>,
    #[props(into, default)] fallback: Option<Element>,
    children: Element,
) -> Element {
    let os_ok = match os {
        Some(expected) => use_trait::<PlatformOs>() == expected,
        None => true,
    };
    let toolkit_ok = match toolkit {
        Some(expected) => use_trait::<HostToolkit>() == expected,
        None => true,
    };
    if os_ok && toolkit_ok {
        children
    } else {
        fallback.unwrap_or_else(VNode::empty)
    }
}

/// Properties for [`TraitSwitch`].
#[derive(Props)]
pub struct TraitSwitchProps<K: TraitKey> {
    #[props(default)]
    pub cases: Vec<(K::Value, Element)>,
    #[props(into, default)]
    pub fallback: Option<Element>,
}

impl<K: TraitKey> Clone for TraitSwitchProps<K> {
    fn clone(&self) -> Self {
        Self {
            cases: self.cases.clone(),
            fallback: self.fallback.clone(),
        }
    }
}

impl<K: TraitKey> PartialEq for TraitSwitchProps<K> {
    fn eq(&self, other: &Self) -> bool {
        self.cases == other.cases && self.fallback == other.fallback
    }
}

/// Selects the first branch whose key value matches `use_trait::<K>()`, falling back to `fallback`.
#[allow(non_snake_case)]
pub fn TraitSwitch<K: TraitKey>(props: TraitSwitchProps<K>) -> Element {
    let current = use_trait::<K>();
    for (expected, elem) in props.cases {
        if expected == current {
            return elem;
        }
    }
    props.fallback.unwrap_or_else(VNode::empty)
}

/// Properties for [`TraitValueScope`].
#[derive(Props)]
pub struct TraitValueScopeProps<K: TraitKey> {
    pub value: K::Value,
    pub children: Element,
}

impl<K: TraitKey> Clone for TraitValueScopeProps<K> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            children: self.children.clone(),
        }
    }
}

impl<K: TraitKey> PartialEq for TraitValueScopeProps<K> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value && self.children == other.children
    }
}

/// Convenience helper wrapping a single `TraitScope` override inline in `rsx!`.
#[allow(non_snake_case)]
pub fn TraitValueScope<K: TraitKey>(props: TraitValueScopeProps<K>) -> Element {
    let overrides = TraitOverrides::single::<K>(props.value);
    let children = props.children;
    rsx! {
        TraitScope {
            overrides,
            {children}
        }
    }
}
