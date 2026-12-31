//! Reactive trait store & lexical override context powered by [`nativeview_reactive::Trigger`].
//!
//! Updating any trait `K` notifies strictly `K`'s single per-trait `Trigger` (plus `any_trigger`
//! for `use_environment` readers) with **0 heap allocations** in steady state and zero lock/borrow
//! contention during downstream effect flushes.

use std::any::TypeId;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_reactive::{
    batch, current_scope_id, has_current_runtime, provide_context, provide_context_in_scope,
    try_use_context, LocalSignal, ScopeId, Trigger,
};

pub use super::window::{
    decode_display_corners_payload, decode_display_cutout_payload, decode_keyboard_insets_payload,
    decode_safe_area_insets_payload, WindowTraitDispatch,
};
use super::window::{dispatch_window_records, WindowEventSink};
use super::{
    BrowserViewportAlignment, BuiltinTraitSlot, BuiltinTraits, ColorScheme, DisplayCornerRadii,
    DisplayCutout, HighContrast, HostToolkit, KeyboardInsets, PlatformOs, PointerKind, Printing,
    RealizedTables, ReducedMotion, SafeAreaInsets, TextScale, TraitEnvironment, TraitKey,
    TraitOverrides, TraitStore, ViewportChangeMask, BUILTIN_TRAIT_COUNT,
};

struct ReactiveStoreInner {
    store: TraitStore,
    owner_scope: ScopeId,
    builtin_triggers: [Option<Trigger>; BUILTIN_TRAIT_COUNT],
    custom_triggers: HashMap<TypeId, Trigger>,
    any_trigger: Option<Trigger>,
}

/// Reactive handle wrapping [`TraitStore`] with per-trait [`Trigger`]s.
///
/// Updating a trait notifies ONLY observers subscribed to that single trait (plus
/// `use_environment` readers), guaranteeing breakpoint-only viewport reactivity and
/// **0 heap allocations** in steady state.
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

impl Eq for ReactiveTraitStore {}

impl ReactiveTraitStore {
    /// Creates a reactive trait store anchored to `owner_scope` (typically [`ScopeId::ROOT`] or
    /// `current_scope_id()`).
    pub fn new_in_scope(store: TraitStore, owner_scope: ScopeId) -> Self {
        Self {
            inner: Rc::new(RefCell::new(ReactiveStoreInner {
                store,
                owner_scope,
                builtin_triggers: [None; BUILTIN_TRAIT_COUNT],
                custom_triggers: HashMap::default(),
                any_trigger: None,
            })),
        }
    }

    /// Creates a reactive trait store anchored to the current reactive scope.
    pub fn new(store: TraitStore) -> Self {
        Self::new_in_scope(store, current_scope_id())
    }

    /// Creates a reactive trait store anchored to [`ScopeId::ROOT`].
    pub fn new_root(store: TraitStore) -> Self {
        Self::new_in_scope(store, ScopeId::ROOT)
    }

    /// Reads trait `K` without subscribing the active reactive observer.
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

    /// Subscribes the currently executing reactive observer strictly to trait `K` and returns
    /// `Some(value)` if `K` is a built-in trait or explicitly set in the root store (`None` when
    /// a custom key has never been set, while still tracking its trigger for future updates).
    #[track_caller]
    pub fn read_explicit_reactive<K: TraitKey>(&self) -> Option<K::Value> {
        let (trigger, value) = {
            let guard = self.inner.borrow();
            let val = guard.store.get_explicit::<K>();
            let existing = if let Some(slot) = K::BUILTIN_SLOT {
                guard.builtin_triggers[slot.index()]
            } else {
                guard.custom_triggers.get(&TypeId::of::<K>()).copied()
            };
            if let Some(t) = existing {
                (t, val)
            } else {
                let owner_scope = guard.owner_scope;
                drop(guard);
                let trig = Trigger::new_in_scope(owner_scope);
                let mut guard = self.inner.borrow_mut();
                let stored = if let Some(slot) = K::BUILTIN_SLOT {
                    *guard.builtin_triggers[slot.index()].get_or_insert(trig)
                } else {
                    *guard.custom_triggers.entry(TypeId::of::<K>()).or_insert(trig)
                };
                (stored, val)
            }
        };
        trigger.track();
        value
    }

    /// Subscribes the currently executing reactive observer strictly to trait `K` and returns its
    /// current value (0 heap allocations in steady state).
    #[track_caller]
    pub fn read_reactive<K: TraitKey>(&self) -> K::Value {
        self.read_explicit_reactive::<K>()
            .unwrap_or_else(K::default_value)
    }

    /// Subscribes the currently executing reactive observer to any environment change and returns
    /// a cloned [`TraitEnvironment`].
    #[track_caller]
    pub fn read_environment_reactive(&self) -> TraitEnvironment {
        let (trigger, env) = {
            let guard = self.inner.borrow();
            let env = guard.store.environment().clone();
            if let Some(t) = guard.any_trigger {
                (t, env)
            } else {
                let owner_scope = guard.owner_scope;
                drop(guard);
                let trig = Trigger::new_in_scope(owner_scope);
                let mut guard = self.inner.borrow_mut();
                let stored = *guard.any_trigger.get_or_insert(trig);
                (stored, env)
            }
        };
        trigger.track();
        env
    }

    /// Updates trait `K`, notifying ONLY `K`'s trigger (and `any_trigger`) iff the value actually
    /// changed. Performs **0 heap allocations** in steady state.
    pub fn set<K: TraitKey>(&self, value: K::Value) -> bool {
        let (target_trig, any_trig) = {
            let mut guard = self.inner.borrow_mut();
            if !guard.store.set::<K>(value) {
                return false;
            }
            let target = if let Some(slot) = K::BUILTIN_SLOT {
                guard.builtin_triggers[slot.index()]
            } else {
                guard.custom_triggers.get(&TypeId::of::<K>()).copied()
            };
            (target, guard.any_trigger)
        };
        // Notify strictly outside RefCell borrow, batched so observers reading both `K` and
        // `use_environment()` run once in `FlushMode::Auto`.
        let notify = || {
            if let Some(t) = target_trig {
                t.notify();
            }
            if let Some(t) = any_trig {
                t.notify();
            }
        };
        if has_current_runtime() {
            batch(notify);
        } else {
            notify();
        }
        true
    }

    /// Updates [`BrowserViewportAlignment`], notifying only subscribers reading that slot (and
    /// `use_environment()` readers) when the sanitized alignment changes.
    #[inline]
    pub fn set_browser_viewport_alignment(&self, alignment: BrowserViewportAlignment) -> bool {
        self.set::<BrowserViewportAlignment>(alignment)
    }

    /// Updates viewport dimensions with breakpoint-only reactivity (0 heap allocations in steady state).
    pub fn update_viewport(&self, width: f32, height: f32) -> ViewportChangeMask {
        let (mask, triggers) = {
            let mut guard = self.inner.borrow_mut();
            let mask = guard.store.update_viewport(width, height);
            if !mask.any_changed() {
                return mask;
            }
            let trigs = [
                mask.size_class_changed
                    .then(|| guard.builtin_triggers[BuiltinTraitSlot::SizeClass.index()])
                    .flatten(),
                mask.vertical_size_class_changed
                    .then(|| guard.builtin_triggers[BuiltinTraitSlot::VerticalSizeClass.index()])
                    .flatten(),
                mask.orientation_changed
                    .then(|| guard.builtin_triggers[BuiltinTraitSlot::Orientation.index()])
                    .flatten(),
                mask.container_size_changed
                    .then(|| guard.builtin_triggers[BuiltinTraitSlot::ContainerSize.index()])
                    .flatten(),
                guard.any_trigger,
            ];
            (mask, trigs)
        };
        let notify = || {
            for t in triggers.into_iter().flatten() {
                t.notify();
            }
        };
        if has_current_runtime() {
            batch(notify);
        } else {
            notify();
        }
        mask
    }

    /// Applies a batch of [`TraitOverrides`] onto the store, notifying only changed traits.
    pub fn apply_overrides(&self, overrides: &TraitOverrides) {
        let mut stack_trigs: [Option<Trigger>; BUILTIN_TRAIT_COUNT + 1] =
            [None; BUILTIN_TRAIT_COUNT + 1];
        let mut stack_len = 0usize;
        let mut custom_trigs: Option<Vec<Trigger>> = None;

        {
            let mut guard = self.inner.borrow_mut();
            let (changed_builtins, changed_custom) = guard.store.apply_overrides(overrides);
            if changed_builtins == 0 && changed_custom.is_empty() {
                return;
            }
            if changed_builtins != 0 {
                for slot in BuiltinTraitSlot::ALL {
                    if (changed_builtins & slot.bit()) != 0
                        && let Some(t) = guard.builtin_triggers[slot.index()]
                    {
                        stack_trigs[stack_len] = Some(t);
                        stack_len += 1;
                    }
                }
            }
            for tid in changed_custom {
                if let Some(&t) = guard.custom_triggers.get(&tid) {
                    custom_trigs.get_or_insert_with(Vec::new).push(t);
                }
            }
            if let Some(t) = guard.any_trigger {
                stack_trigs[stack_len] = Some(t);
                stack_len += 1;
            }
        }

        let notify = || {
            for t in &mut stack_trigs[..stack_len] {
                if let Some(trig) = t.take() {
                    trig.notify();
                }
            }
            if let Some(extra) = custom_trigs {
                for trig in extra {
                    trig.notify();
                }
            }
        };
        if has_current_runtime() {
            batch(notify);
        } else {
            notify();
        }
    }
}

/// Lexical scope context stored in reactive context, linking an optional root
/// [`ReactiveTraitStore`] with the stack of enclosing `TraitScope` override signals
/// (outermost -> innermost).
///
/// `layers` is reference-counted so every `use_trait::<K>()` read clones only an `Rc` pointer
/// (zero heap allocations even inside deeply nested `TraitScope` trees).
#[derive(Clone, Default)]
pub struct TraitScopeContext {
    /// Optional root [`ReactiveTraitStore`] backing inherited environment traits.
    pub root_store: Option<ReactiveTraitStore>,
    /// Reference-counted stack of enclosing `TraitScope` override layers (outermost to innermost).
    pub layers: Option<Rc<Vec<LocalSignal<TraitOverrides>>>>,
}

impl TraitScopeContext {
    /// Creates a root context wrapping `store`.
    #[inline]
    pub fn with_root(store: ReactiveTraitStore) -> Self {
        Self {
            root_store: Some(store),
            layers: None,
        }
    }

    /// Creates a child context appending `layer` onto `self`'s existing override stack.
    pub fn with_layer(&self, layer: LocalSignal<TraitOverrides>) -> Self {
        let mut layers = self.layers.as_deref().cloned().unwrap_or_default();
        layers.push(layer);
        Self {
            root_store: self.root_store.clone(),
            layers: Some(Rc::new(layers)),
        }
    }
}

/// Provides `store` directly into the current reactive scope (e.g. `ScopeId::ROOT`) so
/// [`use_trait`], [`use_environment`], and [`use_trait_store`] resolve it automatically.
pub fn provide_root_trait_store(store: ReactiveTraitStore) {
    provide_context(TraitScopeContext::with_root(store.clone()));
    provide_context(store);
}

/// Roots the traits of an app rendered ahead of the host it will run on (a server rendering
/// HTML for a browser) in that host: `platform`, plus the host-environment `batch` the host
/// reports before its first frame (`NV_EVENT_WINDOW_HOST_ENVIRONMENT`: toolkit and realized
/// tables). Controls then choose the same native leaf or own drawing as the hydrating client.
/// Call inside the surface's runtime before its first commit.
pub fn provide_root_host_traits(platform: PlatformOs, batch: &[u8]) {
    let traits = ReactiveTraitStore::new_root(TraitStore::from_builtins(BuiltinTraits::for_platform(
        platform,
        HostToolkit::Headless,
    )));
    let _ = dispatch_window_events(batch, &traits);
    provide_root_trait_store_in_scope(ScopeId::ROOT, traits);
}

/// Provides `store` directly into an explicit `scope`.
pub fn provide_root_trait_store_in_scope(scope: ScopeId, store: ReactiveTraitStore) {
    provide_context_in_scope(scope, TraitScopeContext::with_root(store.clone()));
    provide_context_in_scope(scope, store);
}

/// Returns the active root [`ReactiveTraitStore`], if a provider is mounted in an ancestor scope.
#[inline]
pub fn use_trait_store() -> Option<ReactiveTraitStore> {
    try_use_context::<TraitScopeContext>().and_then(|ctx| ctx.root_store)
}

/// Reads trait `K` together with whether it came from an enclosing `TraitScope` override
/// (`true`) versus the root [`ReactiveTraitStore`] or default (`false`). Zero heap allocations.
#[track_caller]
pub fn use_trait_with_source<K: TraitKey>() -> (K::Value, bool) {
    let Some(ctx) = try_use_context::<TraitScopeContext>() else {
        return (K::default_value(), false);
    };
    if let Some(ref layers) = ctx.layers {
        for &layer_sig in layers.iter().rev() {
            if let Ok(Some(val)) = layer_sig.try_with(|layer| layer.get::<K>()) {
                return (val, true);
            }
        }
    }
    if let Some(ref store) = ctx.root_store {
        return (store.read_reactive::<K>(), false);
    }
    (K::default_value(), false)
}

/// Reads trait `K` reactively only when explicitly provided by an enclosing `TraitScope` or
/// stored on the root [`ReactiveTraitStore`] (returns `None` for unset custom traits while still
/// subscribing to future root updates). Zero heap allocations in steady state.
#[track_caller]
pub fn try_use_trait<K: TraitKey>() -> Option<K::Value> {
    let ctx = try_use_context::<TraitScopeContext>()?;
    if let Some(ref layers) = ctx.layers {
        for &layer_sig in layers.iter().rev() {
            if let Ok(Some(val)) = layer_sig.try_with(|layer| layer.get::<K>()) {
                return Some(val);
            }
        }
    }
    ctx.root_store
        .as_ref()
        .and_then(|store| store.read_explicit_reactive::<K>())
}

/// Reads trait `K` from the nearest enclosing `TraitScope` or root [`ReactiveTraitStore`].
#[track_caller]
#[inline]
pub fn use_trait<K: TraitKey>() -> K::Value {
    use_trait_with_source::<K>().0
}

/// Returns the full effective [`TraitEnvironment`] at the current point in the reactive tree.
#[track_caller]
pub fn use_environment() -> TraitEnvironment {
    let Some(ctx) = try_use_context::<TraitScopeContext>() else {
        return TraitEnvironment::default();
    };
    let mut env = match ctx.root_store {
        Some(ref store) => store.read_environment_reactive(),
        None => TraitEnvironment::default(),
    };
    if let Some(ref layers) = ctx.layers {
        for &layer_sig in layers.iter() {
            let _ = layer_sig.try_with(|layer| {
                env = layer.apply_onto(&env);
            });
        }
    }
    env
}

// ---------------------------------------------------------------------------
// Canonical SERVICE_WINDOW event dispatch
// ---------------------------------------------------------------------------

impl WindowEventSink for ReactiveTraitStore {
    #[inline]
    fn set_keyboard_insets(&self, insets: KeyboardInsets) -> bool {
        self.set::<KeyboardInsets>(insets)
    }

    #[inline]
    fn set_safe_area_insets(&self, insets: SafeAreaInsets) -> bool {
        self.set::<SafeAreaInsets>(insets)
    }

    fn set_host_environment(&self, toolkit: HostToolkit, tables: RealizedTables) -> bool {
        if self.peek::<HostToolkit>() == toolkit && self.peek::<RealizedTables>() == tables {
            return false;
        }
        // One batch, so no control re-resolves against a new toolkit with the old tables.
        let mut overrides = TraitOverrides::new();
        overrides.set::<HostToolkit>(toolkit);
        overrides.set::<RealizedTables>(tables);
        self.apply_overrides(&overrides);
        true
    }

    #[inline]
    fn set_reduced_motion(&self, reduced: bool) -> bool {
        self.set::<ReducedMotion>(reduced)
    }

    #[inline]
    fn set_pointer_kind(&self, kind: PointerKind) -> bool {
        self.set::<PointerKind>(kind)
    }

    #[inline]
    fn set_display_cutout(&self, cutout: DisplayCutout) -> bool {
        self.set::<DisplayCutout>(cutout)
    }

    #[inline]
    fn set_display_corners(&self, corners: DisplayCornerRadii) -> bool {
        self.set::<DisplayCornerRadii>(corners)
    }

    #[inline]
    fn set_color_scheme(&self, scheme: ColorScheme) -> bool {
        self.set::<ColorScheme>(scheme)
    }

    #[inline]
    fn set_high_contrast(&self, high_contrast: bool) -> bool {
        self.set::<HighContrast>(high_contrast)
    }

    #[inline]
    fn set_printing(&self, printing: bool) -> bool {
        self.set::<Printing>(printing)
    }

    #[inline]
    fn set_text_scale(&self, scale: f32) -> bool {
        self.set::<TextScale>(scale)
    }
}

/// Scans `batch`, updating `traits` directly for canonical `SERVICE_WINDOW` push records
/// (insets and the host environment).
#[inline]
pub fn dispatch_window_events(
    batch: &[u8],
    traits: &ReactiveTraitStore,
) -> Option<WindowTraitDispatch> {
    dispatch_window_records(batch, traits)
}
