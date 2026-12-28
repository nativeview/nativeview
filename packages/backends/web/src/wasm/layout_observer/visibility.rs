//! Lazy grouped `wasm32` [`web_sys::IntersectionObserver`] delivering `LayoutEvent::Visibility`
//! transitions with zero DOM readbacks (`[INV:web-no-dom-readback]`).
//!
//! - Groups elements into one browser `IntersectionObserver` per unique
//!   `(threshold_bp, [top, right, bottom, left])` option bucket.
//! - Maps `IntersectionObserverEntry.target` back to [`NodeId`] via a Rust-owned `js_sys::WeakMap`
//!   (zero attribute/dataset reads, zero `getBoundingClientRect`).
//! - Uses `Weak` state capture inside JS callbacks + [`Drop`] on [`VisibilityDomObserver`] so
//!   ordinary backend teardown disconnects every observer with zero `Rc` leaks.
//! - Guards queued observer callbacks by `(bucket, bucket_gen)` and persists `once` completion
//!   across subsequent commits/re-seeds until actual unsubscribe or option change.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use nativeview_abi::hash::HashMap;
use nativeview_abi::{
    LayoutEvent, NodeId, VisibilityEventInput, VisibilityOptions, NV_VISIBILITY_THRESHOLD_SCALE,
};
use nativeview_engine::{read_visibility_key, InteractionTracker};
use nativeview_layout::{DisplayEnv, StyleCascade};
use nativeview_store::{ChangeSet, NodeStore, NvTable};
use nativeview_tables::media::{MediaContrastPref, MediaEnv};
use nativeview_tables::tables::{
    Accessibility, Display, Interaction, Layout, Overlay, Responsive, Visibility, Visual,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::events::{EventSinks, WebEventState};

type BucketKey = (u16, [i16; 4]);

struct ActiveIntersectionObserver {
    observer: web_sys::IntersectionObserver,
    _cb: Closure<dyn Fn(js_sys::Array)>,
    gen_id: u64,
    count: usize,
}

impl Drop for ActiveIntersectionObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

struct ObservedVisNode {
    el: web_sys::Element,
    bucket: BucketKey,
    bucket_gen: u64,
    once: bool,
    fired_once: bool,
    style_hidden: bool,
    last_geom: Option<(bool, f32, f32, f32)>,
    last_visible: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct EnvSig {
    w: u32, h: u32, dark: bool, rm: bool, coarse: bool, tier: u8, print: bool,
    contrast: MediaContrastPref, fc: bool,
    interaction_rev: u64,
}

impl EnvSig {
    #[inline]
    fn from_env(media: &MediaEnv, interaction: Option<&InteractionTracker>) -> Self {
        Self {
            w: media.width_pt.to_bits(), h: media.height_pt.to_bits(),
            dark: media.dark_mode, rm: media.reduced_motion, coarse: media.coarse_pointer,
            tier: media.device_tier as u8, print: media.is_print,
            contrast: media.contrast, fc: media.forced_colors,
            interaction_rev: interaction.map_or(0, InteractionTracker::revision),
        }
    }
}

/// Pure-Rust effective visibility check (`display: none`, `opacity <= 0`, CSS-inherited
/// `visibility: hidden` honoring closer `visibility: visible` overrides, `@media` / `show_on` /
/// closed overlays / live interaction & semantic states) via [`StyleCascade`] + [`DisplayEnv`]
/// over an unbounded cycle-safe ancestor walk — strictly zero DOM readbacks (`[INV:web-no-dom-readback]`).
///
/// Note: `@container` query scopes on `DisplayEnv` are crate-private layout-engine state populated
/// only by native Taffy layout (Web delegates box layout to the browser without DOM readbacks).
fn is_style_visually_hidden(
    store: &NodeStore,
    id: NodeId,
    media: &MediaEnv,
    interaction: Option<&InteractionTracker>,
) -> bool {
    let mut env = DisplayEnv::default();
    env.media = Some(media);
    env.interaction = interaction;
    let cascade = StyleCascade { responsive: &env, interaction, inert: None };
    let mut resolved_vis = Visibility::Inherit;
    let mut cur = Some(id);
    let mut slow = cur;
    let mut step = false;
    while let Some(n) = cur {
        if !store.is_live(n) {
            return true;
        }
        if cascade.display(store, n) == Display::None {
            return true;
        }
        if cascade.scalar(store, n, Visual::OPACITY) <= 0.0 {
            return true;
        }
        if resolved_vis == Visibility::Inherit {
            let vis = cascade.scalar(store, n, Visual::VISIBILITY);
            if vis != Visibility::Inherit {
                resolved_vis = vis;
                if resolved_vis == Visibility::Hidden {
                    return true;
                }
            }
        }
        cur = store.parent(n).filter(|&p| p != n);
        if step {
            slow = slow.and_then(|s| store.parent(s).filter(|&p| p != s));
            if cur.is_some() && cur == slow {
                break;
            }
        }
        step = !step;
    }
    false
}

#[derive(Default)]
struct SharedVisibilityState {
    entries: HashMap<NodeId, ObservedVisNode>,
    /// Nodes whose `once: true` observation already fired; survives later layout commits/re-seeds
    /// until actual unsubscribe, removal, option/owner change, or `clear()`.
    completed_once: HashMap<NodeId, BucketKey>,
    buckets: HashMap<BucketKey, ActiveIntersectionObserver>,
    next_bucket_gen: u64,
    element_to_id: Option<js_sys::WeakMap>,
    batch: Vec<VisibilityEventInput>,
    to_unobserve: Vec<(NodeId, BucketKey)>,
    dead: Vec<ActiveIntersectionObserver>,
}

/// Manages lazy grouped `IntersectionObserver` instances for `LayoutEvent::Visibility`.
#[derive(Default)]
pub(crate) struct VisibilityDomObserver {
    sinks: Option<EventSinks>,
    shared: Rc<RefCell<SharedVisibilityState>>,
    style_transitions: Vec<VisibilityEventInput>,
    once_done_scratch: Vec<(NodeId, BucketKey)>,
    dead_scratch: Vec<ActiveIntersectionObserver>,
    last_env_sig: Option<EnvSig>,
}

impl Drop for VisibilityDomObserver {
    fn drop(&mut self) {
        self.clear();
    }
}

impl VisibilityDomObserver {
    pub(crate) fn attach(&mut self, sinks: EventSinks) {
        self.sinks = Some(sinks);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        state: &WebEventState,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        media: &MediaEnv,
        interaction: Option<&InteractionTracker>,
    ) {
        let want = state.want_visibility_observer();
        let env_sig = EnvSig::from_env(media, interaction);
        let env_changed = self.last_env_sig != Some(env_sig);
        self.last_env_sig = Some(env_sig);
        self.style_transitions.clear();
        self.once_done_scratch.clear();
        self.dead_scratch.clear();
        let style_transitions = &mut self.style_transitions;
        let once_done = &mut self.once_done_scratch;
        let dead = &mut self.dead_scratch;
        {
            let Ok(mut shared) = self.shared.try_borrow_mut() else {
                return;
            };
            if !want
                && shared.entries.is_empty()
                && shared.buckets.is_empty()
                && shared.completed_once.is_empty()
            {
                return;
            }
            if !want {
                clear_locked_into(&mut shared, dead);
            } else {
                let was_empty = shared.entries.is_empty() && shared.completed_once.is_empty();
                for &id in &changes.removed {
                    shared.completed_once.remove(&id);
                    unobserve_locked(&mut shared, id, dead);
                }
                if let Some(tc) = changes.table(Layout::slot()) {
                    for &id in &tc.detached {
                        shared.completed_once.remove(&id);
                        unobserve_locked(&mut shared, id, dead);
                    }
                    for &id in &tc.nodes {
                        sync_node_locked(&mut shared, self.sinks.as_ref(), &self.shared, store, state, id, live_elements, media, interaction, dead);
                    }
                }
                if !changes.visibility_observer_dirty.is_empty() {
                    // Always reset and re-observe when visibility observer options are dirtied or
                    // cleared so identical-option LIFO owner transitions reset `last_visible`/`fired_once`.
                    for &id in &changes.visibility_observer_dirty {
                        shared.completed_once.remove(&id);
                        unobserve_locked(&mut shared, id, dead);
                        sync_node_locked(&mut shared, self.sinks.as_ref(), &self.shared, store, state, id, live_elements, media, interaction, dead);
                    }
                }
                for &id in &changes.created {
                    sync_node_locked(&mut shared, self.sinks.as_ref(), &self.shared, store, state, id, live_elements, media, interaction, dead);
                }
                for &id in retagged {
                    sync_node_locked(&mut shared, self.sinks.as_ref(), &self.shared, store, state, id, live_elements, media, interaction, dead);
                }
                let active_vis = state.tracker.active_count_of::<Layout>(LayoutEvent::Visibility) as usize;
                let tracked_total = shared.entries.len() + shared.completed_once.len();
                if was_empty && tracked_total < active_vis {
                    for &id in live_elements.keys() {
                        if store.is_live(id) && state.listens::<Layout>(id, LayoutEvent::Visibility) {
                            sync_node_locked(&mut shared, self.sinks.as_ref(), &self.shared, store, state, id, live_elements, media, interaction, dead);
                        }
                    }
                }
                // Re-evaluate pure-Rust `StyleCascade` visibility (`display:none`, `opacity:0`,
                // `visibility:hidden`, `@media` / `show_on`, overlays, interaction & semantic
                // states) on any relevant table or media/interaction change.
                let style_dirty = env_changed
                    || !changes.children.is_empty()
                    || changes.table(Visual::slot()).is_some()
                    || changes.table(Layout::slot()).is_some()
                    || changes.table(Responsive::slot()).is_some()
                    || changes.table(Interaction::slot()).is_some()
                    || changes.table(Accessibility::slot()).is_some()
                    || changes.table(Overlay::slot()).is_some();
                if style_dirty && !shared.entries.is_empty() {
                    reevaluate_style_visibility_locked(
                        &mut shared, store, media, interaction, style_transitions, once_done, dead,
                    );
                }
                if shared.entries.is_empty() {
                    shared.element_to_id = None;
                }
            }
        }
        self.dead_scratch.clear();
    }

    /// Re-evaluates style-driven visibility when `media` or `interaction` changed without any
    /// store mutation (empty commits, `resize_viewport`, or media preference changes when the app
    /// reports `Clean`). Call [`Self::flush_style_transitions`] after releasing caller `RefCell`s.
    pub(crate) fn refresh_style_visibility(
        &mut self,
        store: &NodeStore,
        state: &WebEventState,
        media: &MediaEnv,
        interaction: Option<&InteractionTracker>,
    ) {
        if !state.want_visibility_observer() {
            return;
        }
        let env_sig = EnvSig::from_env(media, interaction);
        if self.last_env_sig == Some(env_sig) {
            return;
        }
        self.last_env_sig = Some(env_sig);
        self.style_transitions.clear();
        self.once_done_scratch.clear();
        self.dead_scratch.clear();
        {
            let Ok(mut shared) = self.shared.try_borrow_mut() else {
                return;
            };
            if shared.entries.is_empty() {
                return;
            }
            reevaluate_style_visibility_locked(
                &mut shared,
                store,
                media,
                interaction,
                &mut self.style_transitions,
                &mut self.once_done_scratch,
                &mut self.dead_scratch,
            );
            if shared.entries.is_empty() {
                shared.element_to_id = None;
            }
        }
        self.dead_scratch.clear();
    }

    /// Emits and clears any pending style-driven visibility transitions (must be called only once
    /// caller `event_state` / `interaction_tracker` `RefCell` borrows have been dropped).
    pub(crate) fn flush_style_transitions(&mut self) {
        if !self.style_transitions.is_empty()
            && let Some(sinks) = self.sinks.as_ref()
        {
            let batch = &self.style_transitions;
            sinks.emit(|q, surface, timestamp| {
                for mut ev in batch.iter().copied() {
                    ev.surface = surface;
                    ev.timestamp = timestamp;
                    q.push_visibility(ev);
                }
            });
            self.style_transitions.clear();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.dead_scratch.clear();
        if let Ok(mut s) = self.shared.try_borrow_mut() {
            clear_locked_into(&mut s, &mut self.dead_scratch);
        }
        self.dead_scratch.clear();
    }

    pub(crate) fn detach(&mut self) {
        self.clear();
        self.sinks = None;
        self.last_env_sig = None;
    }
}

fn reevaluate_style_visibility_locked(
    shared: &mut SharedVisibilityState,
    store: &NodeStore,
    media: &MediaEnv,
    interaction: Option<&InteractionTracker>,
    style_transitions: &mut Vec<VisibilityEventInput>,
    once_done: &mut Vec<(NodeId, BucketKey)>,
    dead: &mut Vec<ActiveIntersectionObserver>,
) {
    for (&id, obs) in shared.entries.iter_mut() {
        let hidden = is_style_visually_hidden(store, id, media, interaction);
        if hidden == obs.style_hidden {
            continue;
        }
        obs.style_hidden = hidden;
        let Some((geom_vis, ratio, vw, vh)) = obs.last_geom else {
            continue;
        };
        let effective = !hidden && geom_vis;
        if obs.last_visible == Some(effective) {
            continue;
        }
        if obs.once && obs.fired_once {
            continue;
        }
        let initial = obs.last_visible.is_none();
        obs.last_visible = Some(effective);
        if obs.once && !effective {
            continue;
        }
        if obs.once && effective {
            obs.fired_once = true;
            once_done.push((id, obs.bucket));
        }
        style_transitions.push(VisibilityEventInput {
            surface: nativeview_abi::SurfaceId::ROOT,
            node: id,
            timestamp: nativeview_abi::TimestampUs::ZERO,
            visible: effective,
            ratio: if hidden { 0.0 } else { ratio },
            visible_width: if hidden { 0.0 } else { vw },
            visible_height: if hidden { 0.0 } else { vh },
            initial,
        });
    }
    for &(id, b) in once_done.iter() {
        shared.completed_once.insert(id, b);
        unobserve_locked(shared, id, dead);
    }
}

fn clear_locked_into(shared: &mut SharedVisibilityState, out: &mut Vec<ActiveIntersectionObserver>) {
    shared.entries.clear();
    shared.completed_once.clear();
    shared.element_to_id = None;
    shared.batch.clear();
    out.extend(shared.buckets.drain().map(|(_, obs)| obs));
}

fn unobserve_locked(
    shared: &mut SharedVisibilityState,
    id: NodeId,
    dead: &mut Vec<ActiveIntersectionObserver>,
) {
    let Some(entry) = shared.entries.remove(&id) else {
        return;
    };
    if let Some(map) = shared.element_to_id.as_ref() {
        let _ = map.delete(entry.el.as_ref());
    }
    let remove_bucket = if let Some(b) = shared.buckets.get_mut(&entry.bucket) {
        b.observer.unobserve(&entry.el);
        b.count = b.count.saturating_sub(1);
        b.count == 0
    } else {
        false
    };
    if remove_bucket && let Some(obs) = shared.buckets.remove(&entry.bucket) {
        dead.push(obs);
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_node_locked(
    shared: &mut SharedVisibilityState,
    sinks: Option<&EventSinks>,
    shared_rc: &Rc<RefCell<SharedVisibilityState>>,
    store: &NodeStore,
    state: &WebEventState,
    id: NodeId,
    live_elements: &HashMap<NodeId, web_sys::Element>,
    media: &MediaEnv,
    interaction: Option<&InteractionTracker>,
    dead: &mut Vec<ActiveIntersectionObserver>,
) {
    if !store.is_live(id) || !state.listens::<Layout>(id, LayoutEvent::Visibility) {
        shared.completed_once.remove(&id);
        unobserve_locked(shared, id, dead);
        return;
    }
    let Some(el) = live_elements.get(&id).cloned() else {
        unobserve_locked(shared, id, dead);
        return;
    };
    let (threshold_bp, once, margins) = read_visibility_key(store, id);
    let bucket: BucketKey = (threshold_bp.min(NV_VISIBILITY_THRESHOLD_SCALE as u16), margins);
    if once && shared.completed_once.get(&id) == Some(&bucket) {
        return;
    }
    if !once {
        shared.completed_once.remove(&id);
    }
    if let Some(existing) = shared.entries.get(&id) {
        if existing.el.is_same_node(Some(&el)) && existing.bucket == bucket && existing.once == once {
            return;
        }
        unobserve_locked(shared, id, dead);
    }
    let Some(sinks) = sinks else {
        return;
    };
    if !shared.buckets.contains_key(&bucket) {
        shared.next_bucket_gen = shared.next_bucket_gen.wrapping_add(1).max(1);
        let bucket_gen = shared.next_bucket_gen;
        let sinks_cb = sinks.clone();
        let weak_shared = Rc::downgrade(shared_rc);
        let cb = Closure::<dyn Fn(js_sys::Array)>::new(move |entries: js_sys::Array| {
            handle_intersection_entries(&sinks_cb, &weak_shared, bucket, bucket_gen, &entries);
        });
        let Some(observer) = new_intersection_observer(cb.as_ref().unchecked_ref(), bucket.0, bucket.1) else {
            return;
        };
        shared.buckets.insert(
            bucket,
            ActiveIntersectionObserver { observer, _cb: cb, gen_id: bucket_gen, count: 0 },
        );
    }
    let map = shared.element_to_id.get_or_insert_with(js_sys::WeakMap::new);
    let _ = map.set(el.as_ref(), &JsValue::from_f64(id.raw() as f64));
    if let Some(b) = shared.buckets.get_mut(&bucket) {
        let bucket_gen = b.gen_id;
        b.observer.observe(&el);
        b.count += 1;
        shared.entries.insert(id, ObservedVisNode {
            el, bucket, bucket_gen, once, fired_once: false,
            style_hidden: is_style_visually_hidden(store, id, media, interaction),
            last_geom: None, last_visible: None,
        });
    }
}

fn new_intersection_observer(cb: &js_sys::Function, threshold_bp: u16, margins: [i16; 4]) -> Option<web_sys::IntersectionObserver> {
    let ctor = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("IntersectionObserver")).ok()?.dyn_into::<js_sys::Function>().ok()?;
    let init = js_sys::Object::new();
    let clamped_bp = threshold_bp.min(NV_VISIBILITY_THRESHOLD_SCALE as u16);
    if clamped_bp == 0 {
        // Observe both `0.0` (0-area sentinels) and `1e-6` so flush-edge touch -> positive overlap fires.
        let thresholds = js_sys::Array::of2(&JsValue::from_f64(0.0), &JsValue::from_f64(1e-6));
        let _ = js_sys::Reflect::set(&init, &JsValue::from_str("threshold"), thresholds.as_ref());
    } else {
        let thr = f64::from(clamped_bp) / f64::from(NV_VISIBILITY_THRESHOLD_SCALE);
        let _ = js_sys::Reflect::set(&init, &JsValue::from_str("threshold"), &JsValue::from_f64(thr));
    }
    if margins != [0, 0, 0, 0] {
        let rm = format!("{}px {}px {}px {}px", margins[0], margins[1], margins[2], margins[3]);
        let _ = js_sys::Reflect::set(&init, &JsValue::from_str("rootMargin"), &JsValue::from_str(&rm));
    }
    let args = js_sys::Array::of2(cb.as_ref(), init.as_ref());
    js_sys::Reflect::construct(&ctor, &args).ok()?.dyn_into::<web_sys::IntersectionObserver>().ok()
}

fn handle_intersection_entries(
    sinks: &EventSinks, weak_shared: &Weak<RefCell<SharedVisibilityState>>,
    bucket: BucketKey, bucket_gen: u64, entries: &js_sys::Array,
) {
    let len = entries.length();
    if len == 0 { return; }
    let Some(shared) = weak_shared.upgrade() else { return; };
    let (batch, dead) = {
        let Ok(mut guard) = shared.try_borrow_mut() else { return; };
        if !guard.buckets.get(&bucket).is_some_and(|b| b.gen_id == bucket_gen) { return; }
        let Ok(state) = sinks.state.try_borrow() else { return; };
        if !state.want_visibility_observer() { return; }
        let mut batch = std::mem::take(&mut guard.batch);
        batch.clear();
        let mut to_unobserve = std::mem::take(&mut guard.to_unobserve);
        to_unobserve.clear();
        let mut dead = std::mem::take(&mut guard.dead);
        dead.clear();
        let thr = f32::from(bucket.0.min(NV_VISIBILITY_THRESHOLD_SCALE as u16)) / NV_VISIBILITY_THRESHOLD_SCALE as f32;

        for i in 0..len {
            let Ok(entry) = entries.get(i).dyn_into::<web_sys::IntersectionObserverEntry>() else { continue; };
            let target = entry.target();
            let Some(id) = guard.element_to_id.as_ref().and_then(|m| m.get(target.as_ref()).as_f64()).and_then(|raw| NodeId::from_raw(raw as u32)) else { continue; };
            if !state.listens::<Layout>(id, LayoutEvent::Visibility) { continue; }
            let Some(obs) = guard.entries.get_mut(&id) else { continue; };
            if !obs.el.is_same_node(Some(&target)) || obs.bucket != bucket || obs.bucket_gen != bucket_gen || (obs.once && obs.fired_once) { continue; }
            let raw_ratio = entry.intersection_ratio() as f32;
            let ratio = if raw_ratio.is_finite() { raw_ratio.clamp(0.0, 1.0) } else { 0.0 };
            let bounds = entry.bounding_client_rect();
            let (bw, bh) = ((bounds.width() as f32).max(0.0), (bounds.height() as f32).max(0.0));
            let rect = entry.intersection_rect();
            let (vw, vh) = ((rect.width() as f32).max(0.0), (rect.height() as f32).max(0.0));
            let geom_visible = VisibilityOptions::classify_intersection(entry.is_intersecting(), bw, bh, vw, vh, ratio, thr);
            let eff_ratio = if bw * bh <= 0.0 && geom_visible { 1.0 } else { ratio };
            obs.last_geom = Some((geom_visible, eff_ratio, vw, vh));
            let visible = !obs.style_hidden && geom_visible;
            let initial = obs.last_visible.is_none();
            if obs.last_visible == Some(visible) { continue; }
            obs.last_visible = Some(visible);
            if obs.once && !visible { continue; }
            if obs.once && visible {
                obs.fired_once = true;
                to_unobserve.push((id, bucket));
            }
            batch.push(VisibilityEventInput {
                surface: sinks.surface_id.get(), node: id, timestamp: nativeview_abi::TimestampUs::ZERO,
                visible,
                ratio: if obs.style_hidden { 0.0 } else { eff_ratio },
                visible_width: if obs.style_hidden { 0.0 } else { vw },
                visible_height: if obs.style_hidden { 0.0 } else { vh },
                initial,
            });
        }
        for &(id, completed_bucket) in &to_unobserve {
            guard.completed_once.insert(id, completed_bucket);
            unobserve_locked(&mut guard, id, &mut dead);
        }
        to_unobserve.clear();
        guard.to_unobserve = to_unobserve;
        (batch, dead)
    };
    let mut dead_reused = dead;
    dead_reused.clear();
    if !batch.is_empty() {
        sinks.emit(|q, surface, timestamp| {
            for mut ev in batch.iter().copied() {
                ev.surface = surface; ev.timestamp = timestamp;
                q.push_visibility(ev);
            }
        });
    }
    if let Ok(mut guard) = shared.try_borrow_mut() {
        let mut reused = batch;
        reused.clear();
        guard.batch = reused;
        guard.dead = dead_reused;
    }
}
