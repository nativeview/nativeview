//! Reactive trait store & lexical override context powered by [`nativeview_reactive::Trigger`].
//!
//! Updating any trait `K` notifies strictly `K`'s single per-trait `Trigger` (plus `any_trigger`
//! for `use_environment` readers) with **0 heap allocations** in steady state and zero lock/borrow
//! contention during downstream effect flushes.

use std::any::TypeId;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::codec::{ByteReader, NvDecode};
use nativeview_abi::hash::HashMap;
use nativeview_abi::{
    finite_non_neg_f32, NvHostEventBatchRef, NvHostEventKind, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_WINDOW_KEYBOARD_INSETS_BYTES,
    NV_WINDOW_SAFE_AREA_INSETS_BYTES, SERVICE_WINDOW,
};
use nativeview_reactive::{
    batch, current_scope_id, has_current_runtime, provide_context, provide_context_in_scope,
    try_use_context, LocalSignal, ScopeId, Trigger,
};

use super::{
    BuiltinTraitSlot, KeyboardInsets, SafeAreaInsets, TraitEnvironment, TraitKey, TraitOverrides,
    TraitStore, ViewportChangeMask, BUILTIN_TRAIT_COUNT,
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

    /// Subscribes the currently executing reactive observer strictly to trait `K` and returns its
    /// current value (0 heap allocations in steady state).
    #[track_caller]
    pub fn read_reactive<K: TraitKey>(&self) -> K::Value {
        let (trigger, value) = {
            let guard = self.inner.borrow();
            let val = guard.store.get::<K>();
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
    pub root_store: Option<ReactiveTraitStore>,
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
// Zero-allocation canonical SERVICE_WINDOW inset event dispatch
// ---------------------------------------------------------------------------

/// Decodes an 8-byte little-endian `NV_EVENT_WINDOW_KEYBOARD_INSETS` payload into a sanitized
/// [`KeyboardInsets`] value (`None` when `payload.len() != 8`).
#[inline]
pub fn decode_keyboard_insets_payload(payload: &[u8]) -> Option<KeyboardInsets> {
    if payload.len() != NV_WINDOW_KEYBOARD_INSETS_BYTES as usize {
        return None;
    }
    let mut reader = ByteReader::new(payload);
    let raw = KeyboardInsets::decode(&mut reader).ok()?;
    Some(KeyboardInsets::new(
        raw.height,
        raw.animation_duration_ms,
        raw.flags,
    ))
}

/// Decodes a 16-byte little-endian `NV_EVENT_WINDOW_SAFE_AREA_INSETS` payload into a sanitized
/// [`SafeAreaInsets`] value (`None` when `payload.len() != 16`).
#[inline]
pub fn decode_safe_area_insets_payload(payload: &[u8]) -> Option<SafeAreaInsets> {
    if payload.len() != NV_WINDOW_SAFE_AREA_INSETS_BYTES as usize {
        return None;
    }
    let mut reader = ByteReader::new(payload);
    let top = finite_non_neg_f32(reader.read_f32().ok()?);
    let right = finite_non_neg_f32(reader.read_f32().ok()?);
    let bottom = finite_non_neg_f32(reader.read_f32().ok()?);
    let left = finite_non_neg_f32(reader.read_f32().ok()?);
    Some(SafeAreaInsets::new(top, right, bottom, left))
}

/// Summary of scanning one canonical `NvHostEventBatch` for window-inset trait records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowTraitDispatch {
    /// `true` iff at least one window-inset trait value changed in `traits`.
    pub any_trait_changed: bool,
    /// `true` iff the batch contained any non-window-inset record requiring host-services routing.
    pub has_other_records: bool,
}

/// Scans `batch` with zero heap allocations, updating `traits` directly for canonical
/// `SERVICE_WINDOW` inset push records (`KeyboardInsets`, `SafeAreaInsets`).
pub fn dispatch_window_inset_events(
    batch: &[u8],
    traits: &ReactiveTraitStore,
) -> Option<WindowTraitDispatch> {
    let parsed = NvHostEventBatchRef::parse(batch).ok()?;
    let mut out = WindowTraitDispatch::default();
    for rec in parsed.iter() {
        if rec.kind == NvHostEventKind::Push && rec.service_id.raw() == SERVICE_WINDOW {
            match rec.method_or_event_or_channel {
                NV_EVENT_WINDOW_KEYBOARD_INSETS => {
                    if let Some(kb) = decode_keyboard_insets_payload(rec.payload) {
                        out.any_trait_changed |= traits.set::<KeyboardInsets>(kb);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_SAFE_AREA_INSETS => {
                    if let Some(sa) = decode_safe_area_insets_payload(rec.payload) {
                        out.any_trait_changed |= traits.set::<SafeAreaInsets>(sa);
                    }
                    continue;
                }
                _ => {}
            }
        }
        out.has_other_records = true;
    }
    Some(out)
}
