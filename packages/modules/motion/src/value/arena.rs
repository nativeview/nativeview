//! [`MotionValueArena`]: the flat slab of motion values, their running animations, and the
//! derived graph, advanced in topological order with zero steady-state allocations.
//!
//! Values are created after the values they derive from, so creation order (kept in `order`,
//! minus disposed slots) is a topological order of the derived graph and one forward pass per
//! tick updates every value exactly once.

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_physics::{VelocityTracker, VelocityTrackerConfig};

use super::binding::{Binding, MotionChannel};
use super::derived::ValueKind;
use super::modifiers::{with_spring, MotionAnimation};
use super::player::ActiveAnimation;
use crate::spring::MotionPreference;

/// Callback run once an animation started with
/// [`MotionValue::animate_with_on_complete`](super::MotionValue::animate_with_on_complete) ends:
/// `true` when it ran to completion, `false` when it was interrupted or cancelled.
pub type CompletionCallback = Box<dyn FnOnce(bool) + Send>;

/// Index of a motion value inside its [`MotionValueArena`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MotionValueId(pub u32);

impl MotionValueId {
    /// The slot index.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Presentation-layer listener (the Web WAAPI driver) notified when trajectories or bindings
/// change. Callbacks run while the arena is locked and must not call back into
/// [`MotionValues`](super::MotionValues).
pub trait MotionValueObserver: Send {
    /// The trajectory of animated root `id` (a source or spring follower) changed: it was set,
    /// started or cancelled an animation, finished, or (follower) retargeted.
    fn trajectory_changed(&mut self, arena: &MotionValueArena, id: MotionValueId);

    /// `node`'s `channel` binding was added (`bound`) or removed.
    fn binding_changed(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel, bound: bool);

    /// Elapsed seconds of `id`'s running animation as presented on screen (Web: the WAAPI
    /// `currentTime`), read when the animation is interrupted. `None` keeps the arena's clock.
    fn presentation_elapsed_s(&mut self, _arena: &MotionValueArena, _id: MotionValueId) -> Option<f32> {
        None
    }

    /// The arena's playback speed multiplier changed.
    fn time_scale_changed(&mut self, _arena: &MotionValueArena, _time_scale: f32) {}
}

/// One motion value.
#[derive(Debug)]
pub(super) struct Slot {
    pub(super) generation: u32,
    pub(super) live: bool,
    pub(super) kind: ValueKind,
    pub(super) value: f32,
    pub(super) velocity: f32,
    pub(super) color: ColorRgba,
    pub(super) anim: Option<ActiveAnimation>,
    /// Arena-unique serial of `anim` (tells a presentation layer's late events apart).
    anim_serial: u32,
    /// Target the spring follower's current animation heads to.
    follow_target: f32,
    tracker: VelocityTracker,
    /// Arena time (s) of the last `set`, for decaying the drag velocity.
    set_at_s: f64,
    /// Value or color changed since the last binding drain.
    pub(super) changed: bool,
}

/// Completion callbacks of animations that ended, with their `finished` flags.
pub(super) type Completions = Vec<(CompletionCallback, bool)>;

/// Dense slab of motion values (see the module docs).
pub struct MotionValueArena {
    pub(super) slots: Vec<Slot>,
    callbacks: Vec<Option<CompletionCallback>>,
    free: Vec<u32>,
    order: Vec<u32>,
    pub(super) bindings: Vec<Binding>,
    pub(super) released: Vec<(NodeId, MotionChannel)>,
    pub(super) completions: Completions,
    notify: Vec<u32>,
    next_serial: u32,
    preference: MotionPreference,
    time_scale: f32,
    clock: fn() -> f64,
    clocked: bool,
    /// Arena time in seconds: accumulated frame time, or the clock in clocked mode.
    time_s: f64,
    needs_frame: bool,
    pub(super) publish_dirty: bool,
    pub(super) override_epoch: u64,
    pub(super) observer: Option<Box<dyn MotionValueObserver>>,
}

impl std::fmt::Debug for MotionValueArena {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MotionValueArena")
            .field("values", &self.order.len())
            .field("bindings", &self.bindings.len())
            .field("needs_frame", &self.needs_frame)
            .finish_non_exhaustive()
    }
}

/// Monotonic seconds since the first call (velocity-tracking timestamps).
#[cfg(not(target_arch = "wasm32"))]
fn monotonic_s() -> f64 {
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

/// `wasm32` has no `Instant`; the Web driver installs `performance.now()` via
/// [`MotionValueArena::set_clock`].
#[cfg(target_arch = "wasm32")]
fn monotonic_s() -> f64 {
    0.0
}

impl Default for MotionValueArena {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionValueArena {
    /// Creates an empty arena with room for 64 values and bindings (grows on demand).
    pub fn new() -> Self {
        Self {
            slots: Vec::with_capacity(64),
            callbacks: Vec::with_capacity(64),
            free: Vec::with_capacity(16),
            order: Vec::with_capacity(64),
            bindings: Vec::with_capacity(64),
            released: Vec::with_capacity(16),
            completions: Vec::with_capacity(16),
            notify: Vec::with_capacity(16),
            next_serial: 0,
            preference: MotionPreference::Full,
            time_scale: 1.0,
            clock: monotonic_s,
            clocked: false,
            time_s: 0.0,
            needs_frame: false,
            publish_dirty: false,
            override_epoch: 1,
            observer: None,
        }
    }

    /// Monotonic epoch bumped whenever any bound value or node binding changes.
    #[inline]
    pub fn override_epoch(&self) -> u64 {
        self.override_epoch
    }

    /// Replaces the monotonic clock (seconds). With `clocked`, animations advance from this
    /// clock on every access instead of from frame ticks (the Web mode, where the browser plays
    /// animations and nothing ticks).
    pub fn set_clock(&mut self, clock: fn() -> f64, clocked: bool) {
        self.clock = clock;
        self.clocked = clocked;
        if clocked {
            self.time_s = clock();
        }
    }

    /// Installs the presentation [`MotionValueObserver`].
    pub fn set_observer(&mut self, observer: Box<dyn MotionValueObserver>) {
        self.observer = Some(observer);
    }

    /// Whether animations advance from the clock rather than frame ticks.
    #[inline]
    pub const fn is_clocked(&self) -> bool {
        self.clocked
    }

    /// The active motion preference.
    #[inline]
    pub const fn preference(&self) -> MotionPreference {
        self.preference
    }

    /// Returns the active playback speed multiplier (defaults to `1.0`).
    #[inline]
    pub const fn time_scale(&self) -> f32 {
        self.time_scale
    }

    /// Sets the playback speed multiplier (`0.05..=8.0`); ignores non-finite/non-positive values.
    pub fn set_time_scale(&mut self, scale: f32) {
        let Some(clamped) = crate::clamp_time_scale(scale) else { return };
        if self.time_scale.to_bits() == clamped.to_bits() { return }
        self.sync_clock();
        self.time_scale = clamped;
        if let Some(mut observer) = self.observer.take() {
            observer.time_scale_changed(self, clamped);
            self.observer = Some(observer);
        }
    }

    /// Whether any animation, unsettled follower, or decaying drag velocity needs another frame.
    #[inline]
    pub const fn needs_frame(&self) -> bool {
        self.needs_frame
    }

    /// Consumes whether any bound value or binding changed since the last call.
    #[inline]
    pub fn take_publish_dirty(&mut self) -> bool {
        std::mem::take(&mut self.publish_dirty)
    }

    #[inline]
    fn slot(&self, id: MotionValueId) -> Option<&Slot> {
        self.slots.get(id.index()).filter(|s| s.live)
    }

    /// Whether `id` refers to a live value of `generation`.
    #[inline]
    pub fn is_live(&self, id: MotionValueId, generation: u32) -> bool {
        self.slot(id).is_some_and(|s| s.generation == generation)
    }

    /// Current value (`0.0` for a disposed value).
    #[inline]
    pub fn value(&self, id: MotionValueId) -> f32 {
        self.slot(id).map_or(0.0, |s| s.value)
    }

    /// Current velocity in units/s (`0.0` for a disposed value).
    #[inline]
    pub fn velocity(&self, id: MotionValueId) -> f32 {
        self.slot(id).map_or(0.0, |s| s.velocity)
    }

    /// Current color of a derived color value (transparent otherwise).
    #[inline]
    pub fn color(&self, id: MotionValueId) -> ColorRgba {
        self.slot(id).map_or(ColorRgba::TRANSPARENT, |s| s.color)
    }

    /// How `id` obtains its value.
    #[inline]
    pub fn kind(&self, id: MotionValueId) -> Option<ValueKind> {
        self.slot(id).map(|s| s.kind)
    }

    /// The running animation of `id` (sources and spring followers).
    #[inline]
    pub fn animation(&self, id: MotionValueId) -> Option<&ActiveAnimation> {
        self.slot(id).and_then(|s| s.anim.as_ref())
    }

    /// Arena-unique serial of `id`'s running animation (see [`Self::finish_presented`]).
    #[inline]
    pub fn animation_serial(&self, id: MotionValueId) -> u32 {
        self.slot(id).map_or(0, |s| s.anim_serial)
    }

    /// The presentation layer finished playing animation `serial` of `id` (Web: the last
    /// track's `finish` event). Completes it now if it is still running, so completion never
    /// depends on the arena clock having reached the end exactly.
    pub fn finish_presented(&mut self, id: MotionValueId, serial: u32) {
        self.sync_clock();
        if let Some(slot) = self.slots.get_mut(id.index()).filter(|s| s.live && s.anim_serial == serial)
            && let Some(anim) = slot.anim.as_mut()
        {
            anim.seek(anim.duration_s());
            self.refresh(0.0);
        }
    }

    #[inline]
    fn serial(&mut self) -> u32 {
        self.next_serial = self.next_serial.wrapping_add(1);
        self.next_serial
    }

    /// Creates a source value starting at `initial`; returns its id and generation.
    pub fn create(&mut self, initial: f32) -> (MotionValueId, u32) {
        self.alloc(ValueKind::Source, initial, ColorRgba::TRANSPARENT)
    }

    /// Creates a value of derived `kind` (spring follower, scalar, color, or velocity), whose
    /// source must be live at `source_generation`. A disposed or recycled source yields a frozen
    /// value (see [`Self::create_detached`]) of what `kind` derives from a source reading `0`.
    pub fn derive(&mut self, kind: ValueKind, source_generation: u32) -> (MotionValueId, u32) {
        self.sync_clock();
        match kind.source().map(MotionValueId) {
            Some(src) if self.is_live(src, source_generation) => {
                let initial = if matches!(kind, ValueKind::Spring { .. }) { self.value(src) } else { 0.0 };
                self.alloc(kind, initial, ColorRgba::TRANSPARENT)
            }
            _ => self.create_detached(kind, 0.0, 0.0),
        }
    }

    /// Creates a value frozen at what `kind` derives from a source at `(value, velocity)` (a
    /// derived value whose source is gone or lives in another arena): a settable source for
    /// scalars, [`ValueKind::FrozenColor`] for colors.
    pub fn create_detached(&mut self, kind: ValueKind, value: f32, velocity: f32) -> (MotionValueId, u32) {
        let (value, _, color) = kind.derive_from(value, velocity);
        self.alloc(kind.frozen(), value, color)
    }

    fn alloc(&mut self, kind: ValueKind, initial: f32, color: ColorRgba) -> (MotionValueId, u32) {
        let initial = if initial.is_finite() { initial } else { 0.0 };
        let slot = Slot {
            generation: 0,
            live: true,
            kind,
            value: initial,
            velocity: 0.0,
            color,
            anim: None,
            anim_serial: 0,
            follow_target: initial,
            tracker: VelocityTracker::new(VelocityTrackerConfig::DRAG),
            set_at_s: 0.0,
            changed: true,
        };
        let idx = match self.free.pop() {
            Some(idx) => {
                let generation = self.slots[idx as usize].generation;
                self.slots[idx as usize] = Slot { generation, ..slot };
                idx
            }
            None => {
                self.slots.push(slot);
                self.callbacks.push(None);
                (self.slots.len() - 1) as u32
            }
        };
        self.order.push(idx);
        self.refresh(0.0);
        let id = MotionValueId(idx);
        (id, self.slots[idx as usize].generation)
    }

    /// Disposes `id`: cancels its animation, removes its bindings, and freezes values derived
    /// from it at their current value (at rest; scalars become settable sources, colors
    /// [`ValueKind::FrozenColor`]). The observer hears
    /// about every frozen value, so presentation layers replace animations rooted at `id`
    /// before the slot is recycled.
    pub fn dispose(&mut self, id: MotionValueId) {
        if self.slot(id).is_none() {
            return;
        }
        self.finish_callback(id.index(), false);
        let idx = id.0;
        let mut i = 0;
        while i < self.bindings.len() {
            if self.bindings[i].value == idx {
                let b = self.bindings.remove(i);
                self.release_binding(b.node, b.channel);
            } else {
                i += 1;
            }
        }
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if slot.live && slot.kind.source() == Some(idx) {
                slot.kind = slot.kind.frozen();
                slot.anim = None;
                slot.velocity = 0.0;
                self.notify.push(i as u32);
            }
        }
        let slot = &mut self.slots[id.index()];
        let had_anim = slot.anim.is_some();
        slot.live = false;
        slot.anim = None;
        slot.generation = slot.generation.wrapping_add(1);
        if had_anim {
            self.notify.push(idx);
        }
        self.override_epoch = self.override_epoch.wrapping_add(1);
        self.order.retain(|&o| o != idx);
        self.free.push(idx);
        // Re-evaluates values downstream of the frozen ones and notifies the observer.
        self.refresh(0.0);
    }

    /// Sets a source value immediately at monotonic `now_ms` (or the arena clock): cancels its
    /// animation (completion `false`; bumps [`Self::animation_serial`]), feeds the drag velocity tracker, and updates every
    /// derived value. Derived values ignore `set`.
    pub fn set(&mut self, id: MotionValueId, value: f32, now_ms: Option<u64>) {
        self.sync_clock();
        if !value.is_finite() || !matches!(self.kind(id), Some(ValueKind::Source)) {
            return;
        }
        let now_ms = now_ms.unwrap_or_else(|| ((self.clock)() * 1000.0) as u64);
        self.finish_callback(id.index(), false);
        let serial = self.serial();
        let slot = &mut self.slots[id.index()];
        slot.anim = None;
        slot.anim_serial = serial;
        slot.tracker.record_at(value - slot.value, now_ms);
        slot.velocity = slot.tracker.velocity_at(now_ms);
        slot.set_at_s = self.time_s;
        // `refresh` sees only changes it makes itself: a moved source is publish-dirty here.
        let moved = slot.value.to_bits() != value.to_bits();
        slot.changed |= moved;
        slot.value = value;
        self.publish_dirty |= moved;
        if moved {
            self.override_epoch = self.override_epoch.wrapping_add(1);
        }
        self.notify.push(id.0);
        self.refresh(0.0);
    }

    /// Starts `animation` on a source from its current value and velocity, interrupting any
    /// running animation (its callback receives `false`). Derived values ignore `animate`.
    pub fn animate(&mut self, id: MotionValueId, animation: MotionAnimation, on_complete: Option<CompletionCallback>) {
        self.sync_clock();
        if !matches!(self.kind(id), Some(ValueKind::Source)) {
            if let Some(cb) = on_complete {
                self.completions.push((cb, false));
            }
            return;
        }
        self.sync_presentation(id);
        self.finish_callback(id.index(), false);
        let preference = self.preference;
        let serial = self.serial();
        let slot = &mut self.slots[id.index()];
        slot.anim_serial = serial;
        let active = animation.start(slot.value, slot.velocity, preference);
        slot.tracker.reset();
        // `refresh` sees only changes it makes itself: a start that moves the value (an instant
        // or reduced-motion animation lands on its target here) is publish-dirty, as in `set`.
        let moved = slot.value.to_bits() != active.value().to_bits();
        slot.changed |= moved;
        (slot.value, slot.velocity) = (active.value(), active.velocity());
        slot.anim = Some(active);
        self.publish_dirty |= moved;
        if moved {
            self.override_epoch = self.override_epoch.wrapping_add(1);
        }
        self.callbacks[id.index()] = on_complete;
        self.notify.push(id.0);
        self.refresh(0.0);
    }

    /// Stops `id`'s animation at its current value (velocity `0`; callback receives `false`).
    /// Bumps [`Self::animation_serial`] even when the animation already ended, so continuations
    /// keyed to it (a `Timeline`'s next part) see the interruption.
    pub fn cancel(&mut self, id: MotionValueId) {
        self.sync_clock();
        if self.slot(id).is_none() {
            return;
        }
        let serial = self.serial();
        self.slots[id.index()].anim_serial = serial;
        if self.animation(id).is_none() {
            return;
        }
        self.sync_presentation(id);
        self.finish_callback(id.index(), false);
        let slot = &mut self.slots[id.index()];
        slot.anim = None;
        slot.velocity = 0.0;
        self.notify.push(id.0);
        self.refresh(0.0);
    }

    /// Applies `preference`: running animations re-resolve for it at once (the observer hears
    /// about each changed trajectory).
    pub fn set_preference(&mut self, preference: MotionPreference) {
        if self.preference == preference {
            return;
        }
        self.sync_clock();
        self.preference = preference;
        let before = self.notify.len();
        for &idx in &self.order {
            if self.slots[idx as usize].anim.is_some() {
                self.notify.push(idx);
            }
        }
        if self.notify.len() > before {
            self.refresh(0.0);
        }
    }

    /// Advances every animation by `dt_s` seconds and re-evaluates the derived graph in
    /// topological order. Returns [`Self::needs_frame`]. Allocates nothing once warm.
    pub fn tick(&mut self, dt_s: f32) -> bool {
        let dt = if dt_s.is_finite() && dt_s > 0.0 { dt_s } else { 0.0 };
        self.refresh(dt);
        self.needs_frame
    }

    /// In clocked mode, advances to the clock's current time (no-op otherwise).
    pub fn sync_clock(&mut self) {
        if self.clocked {
            let dt = ((self.clock)() - self.time_s).max(0.0) as f32;
            if dt > 0.0 {
                self.refresh(dt);
            }
        }
    }

    /// Moves `id`'s running animation to the presentation layer's elapsed time, if reported.
    fn sync_presentation(&mut self, id: MotionValueId) {
        let Some(mut observer) = self.observer.take() else {
            return;
        };
        let elapsed = observer.presentation_elapsed_s(self, id);
        self.observer = Some(observer);
        if let Some(t) = elapsed
            && let Some(slot) = self.slots.get_mut(id.index())
            && let Some(anim) = slot.anim.as_mut()
        {
            anim.seek(t);
            let moved = slot.value.to_bits() != anim.value().to_bits();
            (slot.value, slot.velocity) = (anim.value(), anim.velocity());
            slot.changed |= moved;
            self.publish_dirty |= moved;
            if moved {
                self.override_epoch = self.override_epoch.wrapping_add(1);
            }
        }
    }

    /// Queues slot `idx`'s completion callback with `finished`.
    fn finish_callback(&mut self, idx: usize, finished: bool) {
        if let Some(cb) = self.callbacks.get_mut(idx).and_then(Option::take) {
            self.completions.push((cb, finished));
        }
    }

    /// One topological pass: steps animations by `dt`, retargets followers, and maps derived
    /// values; then notifies the observer of changed trajectories.
    fn refresh(&mut self, dt: f32) {
        self.time_s += f64::from(dt);
        let anim_dt = crate::scale_dt(dt, self.time_scale);
        let pause_s = VelocityTrackerConfig::DRAG.pause_reset_ms.as_u64() as f64 / 1000.0;
        let preference = self.preference;
        let mut active = false;
        let mut changed = false;
        for i in 0..self.order.len() {
            let idx = self.order[i] as usize;
            let kind = self.slots[idx].kind;
            let upstream = kind.source().map(|s| {
                let src = &self.slots[s as usize];
                let target = match (&src.anim, self.clocked) {
                    (Some(anim), true) => anim.final_value().unwrap_or(src.value),
                    _ => src.value,
                };
                (src.value, src.velocity, target)
            });
            let slot = &mut self.slots[idx];
            let (prev_value, prev_color) = (slot.value, slot.color);
            match (kind, upstream) {
                (ValueKind::Source, _) => {
                    if let Some(anim) = slot.anim.as_mut() {
                        let done = anim.step(anim_dt, preference);
                        (slot.value, slot.velocity) = (anim.value(), anim.velocity());
                        if done {
                            slot.anim = None;
                            if let Some(cb) = self.callbacks[idx].take() {
                                self.completions.push((cb, true));
                            }
                            self.notify.push(idx as u32);
                        } else {
                            active = true;
                        }
                    } else if slot.velocity != 0.0 {
                        // Drag velocity decays to zero once `set` pauses (frame time, so it is
                        // deterministic under ticks and follows the clock on the Web).
                        if self.time_s - slot.set_at_s > pause_s {
                            slot.velocity = 0.0;
                        }
                        active |= slot.velocity != 0.0;
                    }
                }
                (ValueKind::Spring { spec, .. }, Some((_, _, target))) => {
                    let moving = slot.anim.is_some() || slot.value.to_bits() != target.to_bits();
                    if moving && slot.follow_target.to_bits() != target.to_bits() || slot.anim.is_none() && moving {
                        self.next_serial = self.next_serial.wrapping_add(1);
                        slot.anim_serial = self.next_serial;
                        slot.follow_target = target;
                        slot.anim = Some(with_spring(target, spec).start(slot.value, slot.velocity, preference));
                        self.notify.push(idx as u32);
                    }
                    if let Some(anim) = slot.anim.as_mut() {
                        let done = anim.step(anim_dt, preference);
                        (slot.value, slot.velocity) = (anim.value(), anim.velocity());
                        if done {
                            slot.anim = None;
                            self.notify.push(idx as u32);
                        } else {
                            active = true;
                        }
                    }
                }
                (kind, Some((v, vel, _))) => {
                    let color;
                    (slot.value, slot.velocity, color) = kind.derive_from(v, vel);
                    if kind.is_color() {
                        slot.color = color;
                    }
                }
                _ => {}
            }
            let moved = slot.value.to_bits() != prev_value.to_bits() || slot.color != prev_color;
            slot.changed |= moved;
            changed |= moved;
        }
        self.needs_frame = active;
        self.publish_dirty |= changed;
        if changed {
            self.override_epoch = self.override_epoch.wrapping_add(1);
        }
        self.notify_observer();
    }

    fn notify_observer(&mut self) {
        if self.notify.is_empty() {
            return;
        }
        // One notification per value, however many changes queued it (in place, no allocation).
        self.notify.sort_unstable();
        self.notify.dedup();
        if let Some(mut observer) = self.observer.take() {
            for i in 0..self.notify.len() {
                observer.trajectory_changed(self, MotionValueId(self.notify[i]));
            }
            self.observer = Some(observer);
        }
        self.notify.clear();
    }

    /// Ids of all live values in topological order.
    #[inline]
    pub fn ids(&self) -> impl Iterator<Item = MotionValueId> + '_ {
        self.order.iter().map(|&i| MotionValueId(i))
    }
}
