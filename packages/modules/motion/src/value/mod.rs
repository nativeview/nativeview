//! Zero-rerender motion values (`MotionValue`) with Reanimated-style composable animations.
//!
//! A [`MotionValue`] is a `Copy` handle into a [`MotionValues`] arena. Setting or animating it
//! never notifies reactive signals and never commits to `NodeStore`: values bound to node
//! channels (`.motion_x(x)`, `.motion_opacity(o)`, `.motion_bg(c)`, ...) reach the screen through
//! [`MotionValueTickHook`] publish-time overrides on native hosts, `MotionValueHook` on compositor backends,
//! and compiled WAAPI animations on the Web (`nativeview-motion-web`).
//!
//! ```rust
//! use nativeview_abi::ColorRgba;
//! use nativeview_motion::value::{
//!     with_decay, with_repeat, with_spring, with_timing, ColorMapping, Extrapolation,
//!     MotionValues, Repeat, ScalarMapping,
//! };
//! use nativeview_motion::{DecaySpec, EasingCurve, SpringSpec};
//!
//! let values = MotionValues::new();
//! let x = values.create(0.0);
//! let scale = values.derived(
//!     x,
//!     ScalarMapping::interpolate(&[-150.0, 0.0, 150.0], &[0.85, 1.0, 0.85], Extrapolation::Clamp),
//! );
//! let bg = values.derived_color(
//!     x,
//!     ColorMapping::interpolate(
//!         &[-150.0, 0.0, 150.0],
//!         &[ColorRgba::rgb(255, 0, 0), ColorRgba::WHITE, ColorRgba::rgb(0, 200, 0)],
//!         Extrapolation::Clamp,
//!     ),
//! );
//! let smooth_x = values.spring(x, SpringSpec::snappy());
//!
//! x.set(150.0); // e.g. from a pan gesture
//! assert_eq!(scale.get(), 0.85);
//! assert_eq!(bg.get(), ColorRgba::rgb(0, 200, 0));
//! assert_eq!(smooth_x.get(), 0.0); // follows on the next frames
//!
//! x.animate(with_spring(0.0, SpringSpec::bouncy()).with_velocity(-800.0));
//! while values.tick(1.0 / 120.0) {}
//! assert_eq!((x.get(), smooth_x.get()), (0.0, 0.0));
//!
//! x.animate(with_repeat(with_timing(360.0, 1000, EasingCurve::Linear), Repeat::Infinite, false));
//! x.animate(with_decay(DecaySpec::apple(), 1200.0).clamp(-300.0, 300.0));
//! x.cancel();
//! ```

mod arena;
mod arena_params;
mod binding;
mod derived;
mod drivers;
pub use drivers::{ClipUncover, ProximityField};
mod interpolate;
mod modifiers;
mod player;
mod registry;
mod stroke;

use std::marker::PhantomData;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{ Mutex, MutexGuard, PoisonError};

use nativeview_abi::{ColorRgba, NodeId};

use crate::spring::{MotionPreference, SpringSpec};
use crate::waker::DriverWaker;

pub use arena::{CompletionCallback, MotionValueArena, MotionValueId, MotionValueObserver};
use arena::Completions;
pub use arena_params::{lane_count_for_kind, ParamBinding};
pub use binding::{Binding, MotionChannel, MotionValueTickHook};
#[cfg(feature = "compositor")]
pub(crate) use binding::route_dirty_tier;
pub use derived::{ColorMapping, ScalarMapping, ValueKind};
pub use interpolate::{
    interpolate, interpolate_color, ColorLut, Extrapolation, InterpolateLut, MAX_INTERPOLATE_STOPS,
};
pub use modifiers::{
    with_clamp, with_decay, with_delay, with_repeat, with_sequence, with_spring, with_timing,
    AnimationNode, MotionAnimation, Repeat, MAX_ANIMATION_NODES,
};
pub use player::{clamp_state, ActiveAnimation, ResolvedSpan};
pub use stroke::{
    stroke_dashoffset_for_progress, with_path_draw, with_path_draw_keyframes,
    with_path_draw_spring, STROKE_DASHARRAY_PARAM, STROKE_DASHARRAY_PARAM_KEY,
    STROKE_DASHOFFSET_PARAM, STROKE_DASHOFFSET_PARAM_KEY,
};
pub(crate) use modifiers::sanitize_bounds;

#[cfg(feature = "view")]
mod animated_signal;
#[cfg(feature = "view")]
mod hooks;
#[cfg(feature = "view")]
pub use animated_signal::use_animated_signal;
#[cfg(feature = "view")]
pub use hooks::{
    provide_motion_values, use_derived_color, use_derived_scalar, use_motion_value,
    use_motion_values, use_spring, use_velocity,
};

#[cfg(test)]
mod tests;

struct Shared {
    arena: Mutex<MotionValueArena>,
    /// Every driving hook's waker, tagged with that hook's [`MotionValueTickHook`] id (one per
    /// surface runtime driving this arena; a single entry in a single-surface app).
    wakers: Mutex<Vec<(u64, DriverWaker)>>,
    /// Lock-free mirror of `arena.time_scale` (`f32::to_bits`) for fast reads from
    /// [`MotionValues::time_scale`] and linked declarative drivers.
    time_scale: AtomicU32,
    /// Wakers of linked declarative drivers notified only when `time_scale` changes.
    time_scale_wakers: Mutex<Vec<(u64, DriverWaker)>>,
}

/// `Copy` handle to a motion value arena shared by app code and the frame driver
/// ([`MotionValueTickHook`], `MotionValueHook`, or the Web WAAPI driver).
///
/// Bindings are keyed by node id, so use one arena per surface. The last surface hook
/// releases its storage. Copied handles cannot alias values on another surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotionValues {
    id: u64,
}

impl Default for MotionValues {
    fn default() -> Self {
        Self::global()
    }
}

#[inline]
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Opaque batch of animation completion callbacks (and optional post-unlock observer
/// notification) deferred by [`MotionValues::with_arena_deferring_completions`] so callers
/// executing under an external lock can run them asynchronously without re-entering that lock.
#[derive(Default)]
pub struct DeferredCompletions {
    completions: Completions,
    post_notify: Option<fn()>,
}

impl std::fmt::Debug for DeferredCompletions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeferredCompletions")
            .field("completions", &self.completions.len())
            .field("has_post_notify", &self.post_notify.is_some())
            .finish()
    }
}

impl DeferredCompletions {
    /// Returns `true` when there are no deferred callbacks or notifications to run.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.completions.is_empty() && self.post_notify.is_none()
    }

    /// Executes any deferred post-unlock notification followed by all queued completion callbacks.
    pub fn run(&mut self) {
        if let Some(notify) = self.post_notify.take() {
            notify();
        }
        MotionValues::run_completions(&mut self.completions);
    }
}

impl MotionValues {
    /// Runs `f` on the locked arena, wakes bound drivers if `f` made a frame necessary, and
    /// returns any queued completion callbacks and post-unlock observer notification in a
    /// [`DeferredCompletions`] batch instead of invoking them synchronously.
    ///
    /// Steady-state calls with no finished animations allocate nothing.
    pub fn with_arena_deferring_completions<R>(
        &self,
        f: impl FnOnce(&mut MotionValueArena) -> R,
    ) -> (R, DeferredCompletions) {
        let Some(shared) = self.shared() else {
            let mut empty = MotionValueArena::empty();
            let result = f(&mut empty);
            let completions = if empty.completions.is_empty() {
                Vec::new()
            } else {
                std::mem::take(&mut empty.completions)
            };
            let post_notify = empty.take_post_unlock_notify();
            return (result, DeferredCompletions { completions, post_notify });
        };
        let (result, wake, completions, post_notify) = {
            let mut arena = lock(&shared.arena);
            let pending = |a: &MotionValueArena| a.needs_frame() || a.has_pending_publish();
            let before = pending(&arena);
            let result = f(&mut arena);
            let scale_bits = arena.time_scale().to_bits();
            if shared.time_scale.load(Ordering::Relaxed) != scale_bits {
                shared.time_scale.store(scale_bits, Ordering::Release);
            }
            let wake = !before && pending(&arena);
            let completions = if arena.completions.is_empty() {
                Vec::new()
            } else {
                std::mem::take(&mut arena.completions)
            };
            let post_notify = arena.take_post_unlock_notify();
            (result, wake, completions, post_notify)
        };
        if wake {
            self.wake_drivers(|_| true);
        }
        (result, DeferredCompletions { completions, post_notify })
    }

    /// Runs `f` on the locked arena, then wakes the bound runtime if `f` made a frame necessary
    /// (an idle arena started animating or changed a bound value) and runs completion callbacks
    /// outside the lock. Reads never wake: a runtime with pending work is already scheduled.
    pub fn with_arena<R>(&self, f: impl FnOnce(&mut MotionValueArena) -> R) -> R {
        let (result, mut deferred) = self.with_arena_deferring_completions(f);
        deferred.run();
        result
    }

    /// Runs `f` on the locked arena without waking or running callbacks.
    #[inline]
    pub fn with_arena_ref<R>(&self, f: impl FnOnce(&MotionValueArena) -> R) -> R {
        let Some(shared) = self.shared() else { return f(&MotionValueArena::empty()) };
        f(&lock(&shared.arena))
    }

    /// Frame driver entry, under one lock: runs `before` (e.g. pruning dead nodes), advances by
    /// `dt_s`, runs `after` (e.g. draining changed bindings), and moves finished callbacks into
    /// `completions` (run them after the call with [`Self::run_completions`]). Returns whether
    /// another frame is needed.
    pub fn tick_collecting(
        &self,
        dt_s: f32,
        completions: &mut Completions,
        before: impl FnOnce(&mut MotionValueArena),
        after: impl FnOnce(&mut MotionValueArena),
    ) -> bool {
        let Some(shared) = self.shared() else { return false };
        let (needs, post_notify) = {
            let mut arena = lock(&shared.arena);
            before(&mut arena);
            let needs = arena.tick(dt_s);
            after(&mut arena);
            if !arena.completions.is_empty() {
                std::mem::swap(&mut arena.completions, completions);
            }
            (needs, arena.take_post_unlock_notify())
        };
        if let Some(notify) = post_notify {
            notify();
        }
        needs
    }

    /// Runs and drains completion callbacks collected by [`Self::tick_collecting`].
    pub fn run_completions(completions: &mut Completions) {
        for (cb, finished) in completions.drain(..) {
            cb(finished);
        }
    }

    /// Advances every value by `dt_s` seconds (tests and custom drivers; hosts use
    /// [`MotionValueTickHook`]). Returns whether another frame is needed.
    pub fn tick(&self, dt_s: f32) -> bool {
        let mut done = Vec::new();
        let needs = self.tick_collecting(dt_s, &mut done, |_| {}, |_| {});
        if done.is_empty() {
            return needs;
        }
        Self::run_completions(&mut done);
        // Callbacks may have started new animations.
        self.with_arena_ref(MotionValueArena::needs_frame)
    }

    /// Makes `set` / `animate` / binding changes wake the driver of hook `owner` (see
    /// `MotionValueTickHook::bind_waker`), waking it now if a frame is already pending.
    ///
    /// The waker is registered before the pending check, so a `set` racing with the bind either
    /// sees the new waker or leaves pending work this check finds: no wake is lost.
    pub(crate) fn bind_waker(&self, owner: u64, waker: DriverWaker) {
        let Some(shared) = self.shared() else { return };
        {
            let mut wakers = lock(&shared.wakers);
            match wakers.iter_mut().find(|(o, _)| *o == owner) {
                Some(entry) => entry.1 = waker,
                None => wakers.push((owner, waker)),
            }
        }
        if self.with_arena_ref(|a| a.needs_frame() || a.publish_dirty) {
            self.wake_drivers(|o| o == owner);
        }
    }

    /// Clears the waker bound by hook `owner` (other hooks' bindings stay). Waits for an
    /// in-flight wake, which runs under the same lock.
    pub(crate) fn unbind_waker(&self, owner: u64) {
        let Some(shared) = self.shared() else { return };
        lock(&shared.wakers).retain(|(o, _)| *o != owner);
    }

    /// Wakes every bound driver whose hook id passes `select`, under the waker lock.
    fn wake_drivers(&self, select: impl Fn(u64) -> bool) {
        let Some(shared) = self.shared() else { return };
        for (_, waker) in lock(&shared.wakers).iter().filter(|(o, _)| select(*o)) {
            waker.wake();
        }
    }

    /// Registers a linked declarative driver's waker to be woken on `time_scale` changes.
    pub(crate) fn bind_time_scale_waker(&self, owner: u64, waker: DriverWaker) {
        let Some(shared) = self.shared() else { return };
        let mut wakers = lock(&shared.time_scale_wakers);
        match wakers.iter_mut().find(|(o, _)| *o == owner) {
            Some(entry) => entry.1 = waker,
            None => wakers.push((owner, waker)),
        }
    }

    /// Removes a linked declarative driver's `time_scale` waker.
    pub(crate) fn unbind_time_scale_waker(&self, owner: u64) {
        let Some(shared) = self.shared() else { return };
        lock(&shared.time_scale_wakers).retain(|(o, _)| *o != owner);
    }

    /// Applies the user's motion preference to running and future animations.
    pub fn set_preference(&self, preference: MotionPreference) {
        self.with_arena(|a| a.set_preference(preference));
    }

    /// Returns the active playback speed multiplier (defaults to `1.0`).
    ///
    /// Lock-free and zero-allocation; applies uniformly to all [`MotionValue`] animations on this
    /// arena and any [`DeclarativeMotionTickHook`](crate::DeclarativeMotionTickHook) or
    /// `MotionDriver` linked to it (such as via [`install_tick_hooks`](crate::install_tick_hooks)).
    #[inline]
    pub fn time_scale(&self) -> f32 {
        self.shared().map_or(1.0, |s| f32::from_bits(s.time_scale.load(Ordering::Acquire)))
    }

    /// Sets the playback speed multiplier (`0.05..=8.0`) applied to animation ticks.
    ///
    /// Finite positive values are clamped to `0.05..=8.0`; non-finite and non-positive values are
    /// ignored. Also applies uniformly to any linked declarative motion drivers on the same
    /// surface.
    pub fn set_time_scale(&self, scale: f32) {
        let Some(shared) = self.shared() else { return };
        let Some(clamped) = crate::clamp_time_scale(scale) else {
            return;
        };
        let prev = shared.time_scale.swap(clamped.to_bits(), Ordering::AcqRel);
        if prev == clamped.to_bits() {
            return;
        }
        self.with_arena(|a| a.set_time_scale(clamped));
        for (_, waker) in lock(&shared.time_scale_wakers).iter() {
            waker.wake();
        }
    }

    #[inline]
    fn handle<T: MotionValueType>(&self, (id, generation): (MotionValueId, u32)) -> MotionValue<T> {
        MotionValue { values: *self, id, generation, _type: PhantomData }
    }

    /// Creates a derived value of `kind` (whose source slot is `source`'s). The source is checked
    /// inside the arena lock before a slot is allocated: a disposed source, or one from another
    /// arena, yields a value frozen at what `kind` derives from it once.
    fn derive<T: MotionValueType>(&self, source: MotionValue<f32>, kind: ValueKind) -> MotionValue<T> {
        if source.values == *self {
            return self.handle(self.with_arena(|a| a.derive(kind, source.generation)));
        }
        let (value, velocity) = source.live(|a| (a.value(source.id), a.velocity(source.id))).unwrap_or_default();
        self.handle(self.with_arena(|a| a.create_detached(kind, value, velocity)))
    }

    /// Creates a source value starting at `initial` (`use_motion_value`).
    pub fn create(&self, initial: f32) -> MotionValue<f32> {
        self.handle(self.with_arena(|a| a.create(initial)))
    }

    /// A color source for [`crate::Timeline::to_color`] and color channel bindings.
    pub fn create_color(&self, initial: ColorRgba) -> MotionValue<ColorRgba> {
        self.handle(self.with_arena(|a| a.create_color(initial)))
    }

    /// Creates a value that follows `source` with spring physics (`use_spring`).
    pub fn spring(&self, source: MotionValue<f32>, spec: SpringSpec) -> MotionValue<f32> {
        self.derive(source, ValueKind::Spring { source: source.id.0, spec })
    }

    /// Creates `map(source)` (`use_derived_scalar`).
    pub fn derived(&self, source: MotionValue<f32>, map: ScalarMapping) -> MotionValue<f32> {
        self.derive(source, ValueKind::Scalar { source: source.id.0, map })
    }

    /// Creates the color `map(source)` (`use_derived_color`).
    pub fn derived_color(&self, source: MotionValue<f32>, map: ColorMapping) -> MotionValue<ColorRgba> {
        self.derive(source, ValueKind::Color { source: source.id.0, map })
    }

    /// Creates the velocity of `source` in units/s (`use_velocity`).
    pub fn velocity_of(&self, source: MotionValue<f32>) -> MotionValue<f32> {
        self.derive(source, ValueKind::Velocity { source: source.id.0 })
    }

    /// Binds `value` to `node`'s `channel` (color channels take `MotionValue<ColorRgba>`). A
    /// disposed value, or one from another arena, is ignored.
    pub fn bind<T: MotionValueType>(&self, node: NodeId, channel: MotionChannel, value: MotionValue<T>) {
        if value.values != *self {
            return;
        }
        self.with_arena(|a| {
            if a.is_live(value.id, value.generation) {
                a.bind(node, channel, value.id);
            }
        });
    }

    /// Removes `node`'s `channel` binding.
    pub fn unbind(&self, node: NodeId, channel: MotionChannel) {
        self.with_arena(|a| a.unbind(node, channel));
    }

    /// Removes `node`'s `channel` binding if it is still bound to `value`.
    pub fn unbind_value<T: MotionValueType>(&self, node: NodeId, channel: MotionChannel, value: MotionValue<T>) {
        if value.values != *self {
            return;
        }
        self.with_arena(|a| {
            // A stale handle never unbinds the live value that recycled its slot.
            if a.is_live(value.id, value.generation) {
                a.unbind_value(node, channel, value.id);
            }
        });
    }
}

/// Value types a [`MotionValue`] carries.
pub trait MotionValueType: Copy + 'static + sealed::Sealed {
    /// Value of a disposed handle.
    const DISPOSED: Self;

    /// Reads the value from `arena`.
    fn read(arena: &MotionValueArena, id: MotionValueId) -> Self;
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for f32 {}
    impl Sealed for nativeview_abi::ColorRgba {}
}

impl MotionValueType for f32 {
    const DISPOSED: Self = 0.0;

    #[inline]
    fn read(arena: &MotionValueArena, id: MotionValueId) -> Self {
        arena.value(id)
    }
}

impl MotionValueType for ColorRgba {
    const DISPOSED: Self = ColorRgba::TRANSPARENT;

    #[inline]
    fn read(arena: &MotionValueArena, id: MotionValueId) -> Self {
        arena.color(id)
    }
}

/// `Copy` handle to one animated value in a [`MotionValues`] arena: `MotionValue<f32>` for
/// scalars, `MotionValue<ColorRgba>` for derived colors.
pub struct MotionValue<T: MotionValueType = f32> {
    values: MotionValues,
    id: MotionValueId,
    generation: u32,
    _type: PhantomData<fn() -> T>,
}

impl<T: MotionValueType> Clone for MotionValue<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: MotionValueType> Copy for MotionValue<T> {}

impl<T: MotionValueType> PartialEq for MotionValue<T> {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values && self.id == other.id && self.generation == other.generation
    }
}

impl<T: MotionValueType> std::fmt::Debug for MotionValue<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MotionValue").field("id", &self.id).field("generation", &self.generation).finish()
    }
}

impl<T: MotionValueType> MotionValue<T> {
    /// The value's arena.
    #[inline]
    pub const fn values(&self) -> MotionValues {
        self.values
    }

    /// The value's slot id.
    #[inline]
    pub const fn id(&self) -> MotionValueId {
        self.id
    }

    #[inline]
    pub(crate) const fn generation(&self) -> u32 {
        self.generation
    }

    #[inline]
    fn live<R>(&self, f: impl FnOnce(&mut MotionValueArena) -> R) -> Option<R> {
        self.values.with_arena(|a| {
            a.sync_clock();
            a.is_live(self.id, self.generation).then(|| f(a))
        })
    }

    /// Current value (the default for a disposed value).
    #[inline]
    pub fn get(&self) -> T {
        self.live(|a| T::read(a, self.id)).unwrap_or(T::DISPOSED)
    }

    /// Whether the handle still refers to a live value.
    #[inline]
    pub fn is_live(&self) -> bool {
        self.live(|_| ()).is_some()
    }

    /// Releases the value (cancelling its animation and removing its bindings).
    pub fn dispose(&self) {
        self.live(|a| a.dispose(self.id));
    }
}

impl MotionValue<f32> {
    /// Current velocity in units/s: analytic while animating, tracked from `set` calls while
    /// dragged, decaying to `0` after 100 ms without updates.
    #[inline]
    pub fn velocity(&self) -> f32 {
        self.live(|a| a.velocity(self.id)).unwrap_or(0.0)
    }

    /// Sets the value now, cancelling any animation (see [`MotionValueArena::set`]).
    #[inline]
    pub fn set(&self, value: f32) {
        self.live(|a| a.set(self.id, value, None));
    }

    /// Sets the value with an explicit monotonic timestamp (e.g. a pointer event's time) for
    /// velocity tracking.
    #[inline]
    pub fn set_at(&self, value: f32, now_ms: u64) {
        self.live(|a| a.set(self.id, value, Some(now_ms)));
    }

    /// Starts `animation` from the current value and velocity.
    #[inline]
    pub fn animate(&self, animation: MotionAnimation) {
        self.live(|a| a.animate(self.id, animation, None));
    }

    /// Starts `animation` and runs `on_complete(finished)` when it ends (`false` when
    /// interrupted, cancelled, or disposed).
    pub fn animate_with_on_complete(&self, animation: MotionAnimation, on_complete: impl FnOnce(bool) + Send + 'static) {
        let cb: CompletionCallback = Box::new(on_complete);
        let mut cb = Some(cb);
        self.live(|a| a.animate(self.id, animation, cb.take()));
        if let Some(cb) = cb {
            cb(false);
        }
    }

}

impl<T: MotionValueType> MotionValue<T> {
    pub(crate) fn animate_parts(&self, parts: Vec<arena::Part>) {
        let mut parts = parts.into_iter();
        if let Some(first) = parts.next() {
            self.live(|a| a.animate_parts(self.id, first, None, parts));
        }
    }

    /// Stops the running animation at its current value.
    #[inline]
    pub fn cancel(&self) {
        self.live(|a| a.cancel(self.id));
    }

    /// [`Self::cancel`], returning the serial of the animation it stopped and where that was
    /// heading (`None` inside: nowhere, it repeats for ever).
    pub(crate) fn interrupt(&self) -> Option<(u32, Option<f32>)> {
        self.live(|a| {
            let running = a.animation(self.id).map(|_| (a.animation_serial(self.id), a.resting_value(self.id)));
            a.cancel(self.id);
            running
        })
        .flatten()
    }

    /// Serial of the last animation (see [`MotionValueArena::animation_serial`]).
    pub(crate) fn animation_serial(&self) -> u32 {
        self.live(|a| a.animation_serial(self.id)).unwrap_or_default()
    }

    /// Whether an animation (or a spring follower) is in flight.
    #[inline]
    pub fn is_animating(&self) -> bool {
        self.live(|a| a.is_slot_animating(self.id)).unwrap_or(false)
    }
}
