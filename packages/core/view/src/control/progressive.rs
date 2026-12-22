//! Generic budgeted progressive mounting ([`ProgressiveMount`], [`Deferred`], [`MountBudget`],
//! and [`ProgressiveHandle`]).
//!
//! Splits large view lists across frames using a single lazily-registered surface-wide
//! [`ViewFrameTick`] scheduler so Frame 1 stays under `< 16 ms` on every platform without any
//! backend or ABI changes. When [`MountBudget::EAGER`] is provided in context (e.g. during SSR
//! or [`crate::ReactiveSurface::render_to_store`]), all items mount synchronously on Frame 1.

use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;

use nativeview_abi::{xxh64, SurfaceId};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id,
    current_surface_waker, in_scope, is_scope_active, on_activate_in_scope, on_cleanup_in_scope,
    on_deactivate_in_scope, try_use_context, untrack, ScopeId, Signal,
};
use nativeview_store::NodeStore;
use nativeview_style::TypedStyle;

use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::events::ViewFrameTick;
use crate::node::Node;
use crate::region::RegionId;
use crate::view::View;

const PROGRESSIVE_SCHEDULER_KEY: u64 = xxh64(b"nv.view.progressive_mount_scheduler", 0);

// ===========================================================================
// Wasm32-safe monotonic frame clock
// ===========================================================================

#[cfg(not(target_arch = "wasm32"))]
struct FrameClock(std::time::Instant);

#[cfg(not(target_arch = "wasm32"))]
impl FrameClock {
    #[inline]
    fn start() -> Self {
        Self(std::time::Instant::now())
    }

    #[inline]
    fn elapsed_us(&self) -> u64 {
        self.0.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
    }
}

#[cfg(target_arch = "wasm32")]
struct FrameClock;

#[cfg(target_arch = "wasm32")]
impl FrameClock {
    #[inline]
    fn start() -> Self {
        Self
    }

    #[inline]
    fn elapsed_us(&self) -> u64 {
        0
    }
}

// ===========================================================================
// MountBudget
// ===========================================================================

/// Controls how [`ProgressiveMount`] and [`Deferred`] pace item mounting across frames.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MountBudget {
    /// Number of items mounted synchronously on Frame 1.
    pub initial_count: usize,
    /// Maximum items mounted per incremental frame tick.
    pub max_items_per_frame: usize,
    /// Soft per-frame time budget in microseconds (enforced on native targets; wasm32 falls back
    /// cleanly to `max_items_per_frame`).
    pub frame_budget_us: u64,
    /// When `true` (e.g. SSR), mount every item synchronously on Frame 1 with zero deferred work.
    pub eager: bool,
}

impl MountBudget {
    /// Balanced default budget: 16 items on Frame 1, up to 12 items or 6 ms per follow-up frame.
    pub const DEFAULT: Self = Self {
        initial_count: 16,
        max_items_per_frame: 12,
        frame_budget_us: 6_000,
        eager: false,
    };

    /// Synchronous eager budget (installed automatically by SSR and `render_to_store`).
    pub const EAGER: Self = Self {
        initial_count: usize::MAX,
        max_items_per_frame: usize::MAX,
        frame_budget_us: u64::MAX,
        eager: true,
    };
}

impl Default for MountBudget {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}

// ===========================================================================
// ProgressiveHandle
// ===========================================================================

#[derive(Default)]
struct HandleState {
    mounted: Rc<Cell<usize>>,
    requested: Rc<Cell<usize>>,
    /// `None` until the bound [`ProgressiveMount`] mounts and reports its item count.
    total: Cell<Option<usize>>,
    sync_floor: Cell<usize>,
    target_signal: Cell<Option<Signal<u64>>>,
}

/// Imperative handle for inspecting progress or synchronously raising the mount floor of a
/// [`ProgressiveMount`] (e.g. jumping to a `#heading` anchor).
#[derive(Clone, Default)]
pub struct ProgressiveHandle {
    inner: Rc<HandleState>,
}

impl ProgressiveHandle {
    /// Creates an unbound [`ProgressiveHandle`] ready to pass to [`ProgressiveMount::handle`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Guarantees that items `0..=index` (clamped to total once mounted) are mounted on the next
    /// reconcile pass, bypassing the per-frame time budget up to that floor. Calls before the
    /// bound [`ProgressiveMount`] mounts raise the floor its first frame mounts through.
    pub fn ensure_mounted(&self, index: usize) {
        let wanted = index.saturating_add(1);
        let wanted = self
            .inner
            .total
            .get()
            .map_or(wanted, |total| wanted.min(total));
        if wanted <= self.inner.mounted.get() {
            return;
        }
        let next_floor = self.inner.sync_floor.get().max(wanted);
        self.inner.sync_floor.set(next_floor);
        if let Some(sig) = self.inner.target_signal.get()
            && next_floor > self.inner.requested.get()
        {
            self.inner.requested.set(next_floor);
            let _ = sig.try_set(next_floor as u64);
        }
    }

    /// Forces all remaining items to mount on the next reconcile pass.
    #[inline]
    pub fn flush_all(&self) {
        self.ensure_mounted(usize::MAX);
    }

    /// Returns `(mounted_count, total_count)`.
    #[inline]
    pub fn progress(&self) -> (usize, usize) {
        (
            self.inner.mounted.get(),
            self.inner.total.get().unwrap_or(0),
        )
    }

    /// Returns `true` when all items have been mounted.
    #[inline]
    pub fn is_complete(&self) -> bool {
        self.inner
            .total
            .get()
            .is_some_and(|total| self.inner.mounted.get() >= total)
    }
}

// ===========================================================================
// Surface-wide ProgressiveMountScheduler (ViewFrameTick)
// ===========================================================================

struct ScheduledJob {
    alive: Rc<Cell<bool>>,
    active: Rc<Cell<bool>>,
    mounted: Rc<Cell<usize>>,
    requested: Rc<Cell<usize>>,
    total: usize,
    max_items_per_frame: usize,
    target_signal: Signal<u64>,
}

#[derive(Default)]
struct ProgressiveMountScheduler {
    jobs: RefCell<Vec<ScheduledJob>>,
}

impl ProgressiveMountScheduler {
    fn new() -> Self {
        Self::default()
    }

    fn register(&self, job: ScheduledJob) {
        self.jobs.borrow_mut().push(job);
    }
}

struct SchedulerTick(Rc<ProgressiveMountScheduler>);

impl ViewFrameTick for SchedulerTick {
    fn tick(&mut self, _store: &NodeStore, _surface: SurfaceId, _now_ms: u64) -> bool {
        let to_advance: Vec<(Signal<u64>, Rc<Cell<usize>>, usize)> = {
            let mut jobs = self.0.jobs.borrow_mut();
            jobs.retain(|j| j.alive.get() && j.mounted.get() < j.total);
            jobs.iter()
                .filter(|j| j.active.get() && j.mounted.get() < j.total)
                .map(|j| {
                    let next = j
                        .mounted
                        .get()
                        .saturating_add(j.max_items_per_frame.max(1))
                        .min(j.total);
                    (j.target_signal, Rc::clone(&j.requested), next)
                })
                .collect()
        };

        let mut ran = false;
        for (sig, requested, next) in to_advance {
            if next > requested.get() {
                requested.set(next);
                if sig.try_set(next as u64).is_ok() {
                    ran = true;
                }
            }
        }
        ran
    }

    fn demand(&self, _now_ms: u64) -> TickDemand {
        let jobs = self.0.jobs.borrow();
        if jobs
            .iter()
            .any(|j| j.alive.get() && j.active.get() && j.mounted.get() < j.total)
        {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }
}

fn register_scheduler_job(cx: &mut MountCx<'_>, scope: ScopeId, job: ScheduledJob) {
    let Some(scheduler) = cx.surface_state(PROGRESSIVE_SCHEDULER_KEY, ProgressiveMountScheduler::new)
    else {
        return;
    };
    let tick_sched = Rc::clone(&scheduler);
    cx.ensure_frame_tick(PROGRESSIVE_SCHEDULER_KEY, move || {
        Box::new(SchedulerTick(tick_sched))
    });

    let alive_cleanup = Rc::clone(&job.alive);
    on_cleanup_in_scope(scope, move || {
        alive_cleanup.set(false);
    });

    let active_deact = Rc::clone(&job.active);
    on_deactivate_in_scope(scope, move || {
        active_deact.set(false);
    });

    let active_act = Rc::clone(&job.active);
    let mounted_act = Rc::clone(&job.mounted);
    let total = job.total;
    on_activate_in_scope(scope, move || {
        active_act.set(true);
        if mounted_act.get() < total {
            current_surface_waker().wake();
        }
    });

    scheduler.register(job);
}

#[inline]
fn resolve_budget(explicit: Option<MountBudget>) -> MountBudget {
    explicit
        .or_else(try_use_context::<MountBudget>)
        .unwrap_or(MountBudget::DEFAULT)
}

// ===========================================================================
// ProgressiveMount
// ===========================================================================

/// Mounts a sequence of items progressively across frames into a zero-wrapper [`RegionId`].
///
/// Frame 1 mounts `initial_count` items synchronously (or all items when [`MountBudget::EAGER`]
/// is active). Remaining items mount on subsequent frames via the surface-wide
/// [`ViewFrameTick`] scheduler while the owning scope is alive and active.
pub struct ProgressiveMount<I, V, F> {
    items: Vec<I>,
    render: F,
    budget: Option<MountBudget>,
    ensure_index: Option<usize>,
    estimated_item_height: Option<f32>,
    handle: Option<ProgressiveHandle>,
    _marker: PhantomData<fn() -> V>,
}

impl<I: 'static, V: View + 'static, F: Fn(I, usize) -> V + 'static> ProgressiveMount<I, V, F> {
    /// Creates a [`ProgressiveMount`] over `items`, rendering each `(item, index)` with `render`.
    #[inline]
    pub fn new(items: impl IntoIterator<Item = I>, render: F) -> Self {
        Self {
            items: items.into_iter().collect(),
            render,
            budget: None,
            ensure_index: None,
            estimated_item_height: None,
            handle: None,
            _marker: PhantomData,
        }
    }

    /// Overrides the context [`MountBudget`] for this instance.
    #[inline]
    pub fn budget(mut self, budget: MountBudget) -> Self {
        self.budget = Some(budget);
        self
    }

    /// Guarantees that items `0..=index` mount synchronously on Frame 1 (e.g. `#anchor` deep link).
    #[inline]
    pub fn ensure_index(mut self, index: Option<usize>) -> Self {
        self.ensure_index = index;
        self
    }

    /// Renders a single tail spacer node sized to `remaining_items * px` until mounting completes,
    /// preventing scrollbar jumps during progressive mount.
    #[inline]
    pub fn estimated_item_height(mut self, px: f32) -> Self {
        self.estimated_item_height = if px > 0.0 { Some(px) } else { None };
        self
    }

    /// Binds a [`ProgressiveHandle`] to inspect progress or trigger [`ProgressiveHandle::ensure_mounted`].
    #[inline]
    pub fn handle(mut self, handle: ProgressiveHandle) -> Self {
        self.handle = Some(handle);
        self
    }
}

impl<I: 'static, V: View + 'static, F: Fn(I, usize) -> V + 'static> View
    for ProgressiveMount<I, V, F>
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let total = self.items.len();
        let handle = self.handle.unwrap_or_default();
        handle.inner.total.set(Some(total));

        if total == 0 {
            handle.inner.mounted.set(0);
            return;
        }

        let budget = resolve_budget(self.budget);
        let ensure_floor = self
            .ensure_index
            .map_or(0, |idx| idx.saturating_add(1))
            .max(handle.inner.sync_floor.get());
        let initial = if budget.eager {
            total
        } else {
            budget.initial_count.max(ensure_floor).min(total)
        };

        let parent = target.parent();
        let palette = target.token_palette();
        let items_group = target.push_group(cx);
        let owner_scope = current_scope_id();
        let render = self.render;

        let mut iter = self.items.into_iter().enumerate();
        let mut mounted_now = 0usize;
        {
            let mut sub = ChildTarget::region(parent, items_group, palette);
            for (idx, item) in iter.by_ref().take(initial) {
                (render)(item, idx).mount(cx, &mut sub);
                mounted_now = idx + 1;
            }
        }
        handle.inner.mounted.set(mounted_now);
        handle.inner.requested.set(mounted_now);

        if mounted_now >= total {
            return;
        }

        // Collect remaining items for incremental mounting across subsequent frames.
        let mut remaining: Vec<Option<I>> = iter.map(|(_, item)| Some(item)).collect();
        let base_idx = mounted_now;

        // Optional single tail spacer to preserve scroll height until complete.
        let spacer_state: Option<(RegionId, ScopeId, Signal<f32>, f32)> =
            self.estimated_item_height.and_then(|item_h| {
                let spacer_group = target.push_group(cx);
                let spacer_scope = create_child_scope(owner_scope)?;
                let height_sig = Signal::new_in_scope(
                    spacer_scope,
                    (total - mounted_now) as f32 * item_h,
                );
                in_scope(spacer_scope, || {
                    let mut sub = ChildTarget::region(parent, spacer_group, palette);
                    Node::new()
                        .style(move || {
                            TypedStyle::new()
                                .width_pct(100.0)
                                .height_px(height_sig.get())
                                .flex_shrink(0.0)
                        })
                        .mount(cx, &mut sub);
                });
                Some((spacer_group, spacer_scope, height_sig, item_h))
            });

        let target_signal = Signal::new_in_scope(owner_scope, mounted_now as u64);
        handle.inner.target_signal.set(Some(target_signal));

        let alive = Rc::new(Cell::new(true));
        let active = Rc::new(Cell::new(is_scope_active(owner_scope)));
        register_scheduler_job(
            cx,
            owner_scope,
            ScheduledJob {
                alive: Rc::clone(&alive),
                active: Rc::clone(&active),
                mounted: Rc::clone(&handle.inner.mounted),
                requested: Rc::clone(&handle.inner.requested),
                total,
                max_items_per_frame: budget.max_items_per_frame.max(1),
                target_signal,
            },
        );

        let handle_eff = handle;
        let mut spacer_slot = spacer_state;
        let budget_us = budget.frame_budget_us;

        create_effect_with_payload_in_scope(owner_scope, move |payload| {
            let requested = (target_signal.get() as usize).min(total);
            let floor = handle_eff.inner.sync_floor.get().min(total);
            let goal = requested.max(floor);
            let mut cur = handle_eff.inner.mounted.get();
            if cur >= goal || cur >= total {
                return;
            }

            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    let clock = FrameClock::start();
                    let mut mounted_this_pass = 0usize;
                    let mut sub = ChildTarget::region(parent, items_group, palette);
                    while cur < goal && cur < total {
                        if mounted_this_pass > 0 && cur >= floor && clock.elapsed_us() >= budget_us {
                            break;
                        }
                        if let Some(item) = remaining[cur - base_idx].take() {
                            (render)(item, cur).mount(cx, &mut sub);
                        }
                        cur += 1;
                        mounted_this_pass += 1;
                    }
                    handle_eff.inner.mounted.set(cur);

                    if cur >= total {
                        if let Some((spacer_group, spacer_scope, _, _)) = spacer_slot.take() {
                            cx.dispose_scope(spacer_scope);
                            cx.regions.clear_region(spacer_group);
                        }
                    } else if let Some((_, _, height_sig, item_h)) = spacer_slot {
                        let _ = height_sig.try_set((total - cur) as f32 * item_h);
                    }
                });
            });
        });
    }
}

// ===========================================================================
// Deferred
// ===========================================================================

/// Defers mounting a heavy view until the frame after initial mount (or mounts synchronously on
/// Frame 1 when [`MountBudget::EAGER`] is active).
pub struct Deferred<V, F, FB = fn() -> ()> {
    render: F,
    fallback: Option<FB>,
    budget: Option<MountBudget>,
    _marker: PhantomData<fn() -> V>,
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> Deferred<V, F, fn() -> ()> {
    /// Creates a [`Deferred`] view that mounts `render()` on the next frame tick.
    #[inline]
    pub fn new(render: F) -> Self {
        Self {
            render,
            fallback: None,
            budget: None,
            _marker: PhantomData,
        }
    }
}

impl<V: View + 'static, F: FnOnce() -> V + 'static, FB> Deferred<V, F, FB> {
    /// Attaches a lightweight placeholder rendered during Frame 1 until the deferred view mounts.
    #[inline]
    pub fn fallback<FV: View + 'static, NewFB: FnOnce() -> FV + 'static>(
        self,
        fallback: NewFB,
    ) -> Deferred<V, F, NewFB> {
        Deferred {
            render: self.render,
            fallback: Some(fallback),
            budget: self.budget,
            _marker: PhantomData,
        }
    }

    /// Overrides the context [`MountBudget`] for this instance.
    #[inline]
    pub fn budget(mut self, budget: MountBudget) -> Self {
        self.budget = Some(budget);
        self
    }
}

impl<V, F, FV, FB> View for Deferred<V, F, FB>
where
    V: View + 'static,
    F: FnOnce() -> V + 'static,
    FV: View + 'static,
    FB: FnOnce() -> FV + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let budget = resolve_budget(self.budget);
        if budget.eager {
            (self.render)().mount(cx, target);
            return;
        }

        let parent = target.parent();
        let palette = target.token_palette();
        let group = target.push_group(cx);
        let owner_scope = current_scope_id();

        let mut fallback_scope: Option<ScopeId> = None;
        if let Some(fb) = self.fallback
            && let Some(fb_scope) = create_child_scope(owner_scope)
        {
            fallback_scope = Some(fb_scope);
            in_scope(fb_scope, || {
                let mut sub = ChildTarget::region(parent, group, palette);
                fb().mount(cx, &mut sub);
            });
        }

        let mounted = Rc::new(Cell::new(0usize));
        let requested = Rc::new(Cell::new(0usize));
        let target_signal = Signal::new_in_scope(owner_scope, 0u64);
        let alive = Rc::new(Cell::new(true));
        let active = Rc::new(Cell::new(is_scope_active(owner_scope)));
        register_scheduler_job(
            cx,
            owner_scope,
            ScheduledJob {
                alive,
                active,
                mounted: Rc::clone(&mounted),
                requested,
                total: 1,
                max_items_per_frame: 1,
                target_signal,
            },
        );

        let mut render_slot = Some(self.render);
        create_effect_with_payload_in_scope(owner_scope, move |payload| {
            if target_signal.get() == 0 || mounted.get() >= 1 {
                return;
            }
            let Some(render_fn) = render_slot.take() else {
                return;
            };
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    if let Some(old_fb) = fallback_scope.take() {
                        cx.dispose_scope(old_fb);
                        cx.regions.clear_region(group);
                    }
                    let mut sub = ChildTarget::region(parent, group, palette);
                    render_fn().mount(cx, &mut sub);
                    mounted.set(1);
                });
            });
        });
    }
}
