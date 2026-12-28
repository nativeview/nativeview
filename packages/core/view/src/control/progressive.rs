//! Generic budgeted progressive mounting ([`ProgressiveMount`], [`Deferred`], [`MountBudget`],
//! and [`ProgressiveHandle`]).
//!
//! Splits large view lists across frames as [`FrameJob`]s of the surface, so Frame 1 stays under
//! `< 16 ms` on every platform without any backend or ABI changes. When [`MountBudget::EAGER`] is provided in context (e.g. during SSR
//! or [`crate::ReactiveSurface::render_to_store`]), all items mount synchronously on Frame 1.

use core::panic::Location;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;

use nativeview_abi::DurationUs;
use nativeview_reactive::{
    ScopeId, Signal, create_child_scope_at, current_scope_id, in_scope, on_cleanup, try_use_context,
};
use nativeview_store::TokenPaletteId;
use nativeview_style::TypedStyle;

use crate::context::{ChildTarget, MountCx};
use crate::events::{
    FrameJob, FrameJobHandle, FrameRank, FrameShare, FrameStep, register_frame_job,
};
use crate::node::Node;
use crate::origins::WrittenBy;
use crate::region::RegionId;
use crate::view::View;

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
    /// Per-frame time budget in microseconds, shared with the surface's other [`FrameJob`]s.
    pub frame_budget_us: DurationUs,
    /// When `true` (e.g. SSR), mount every item synchronously on Frame 1 with zero deferred work.
    pub eager: bool,
}

impl MountBudget {
    /// Balanced default budget: 16 items on Frame 1, up to 12 items or 6 ms per follow-up frame.
    pub const DEFAULT: Self = Self {
        initial_count: 16,
        max_items_per_frame: 12,
        frame_budget_us: DurationUs(6_000),
        eager: false,
    };

    /// Synchronous eager budget (installed automatically by SSR and `render_to_store`).
    pub const EAGER: Self = Self {
        initial_count: usize::MAX,
        max_items_per_frame: usize::MAX,
        frame_budget_us: DurationUs(u64::MAX),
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
    mounted: Cell<usize>,
    /// `None` until the bound [`ProgressiveMount`] mounts and reports its item count.
    total: Cell<Option<usize>>,
    sync_floor: Cell<usize>,
    /// Set while items remain.
    job: RefCell<Option<FrameJobHandle>>,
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
        if let Some(job) = &*self.inner.job.borrow() {
            job.request();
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

#[inline]
fn resolve_budget(explicit: Option<MountBudget>) -> MountBudget {
    explicit
        .or_else(try_use_context::<MountBudget>)
        .unwrap_or(MountBudget::DEFAULT)
}

// ===========================================================================
// ProgressiveMount
// ===========================================================================

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct EnsureIndex(usize);

/// Mounts a sequence of items progressively across frames into a zero-wrapper [`RegionId`].
///
/// Frame 1 mounts `initial_count` items synchronously (or all items when [`MountBudget::EAGER`]
/// is active). Remaining items mount on subsequent frames as a [`FrameJob`] while the owning
/// scope is alive and active.
pub struct ProgressiveMount<I, V, F> {
    items: Vec<I>,
    render: F,
    budget: Option<MountBudget>,
    ensure_index: Option<EnsureIndex>,
    estimated_item_height: Option<f32>,
    handle: Option<ProgressiveHandle>,
    place: &'static Location<'static>,
    _marker: PhantomData<fn() -> V>,
}

impl<I: 'static, V: View + 'static, F: Fn(I, usize) -> V + 'static> ProgressiveMount<I, V, F> {
    /// Creates a [`ProgressiveMount`] over `items`, rendering each `(item, index)` with `render`.
    #[track_caller]
    #[inline]
    pub fn new(items: impl IntoIterator<Item = I>, render: F) -> Self {
        Self {
            items: items.into_iter().collect(),
            render,
            budget: None,
            ensure_index: None,
            estimated_item_height: None,
            handle: None,
            place: Location::caller(),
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
        self.ensure_index = index.map(EnsureIndex);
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
            .map_or(0, |idx| idx.0.saturating_add(1))
            .max(handle.inner.sync_floor.get());
        let initial = if budget.eager {
            total
        } else {
            budget.initial_count.max(ensure_floor).min(total)
        };

        let palette = target.token_palette();
        let items_group = target.push_group(cx);
        let owner_scope = current_scope_id();
        let render = self.render;

        let mut iter = self.items.into_iter().enumerate();
        let mut mounted_now = 0usize;
        {
            let mut sub = ChildTarget::region(items_group, palette);
            for (idx, item) in iter.by_ref().take(initial) {
                (render)(item, idx).mount(cx, &mut sub);
                mounted_now = idx + 1;
            }
        }
        handle.inner.mounted.set(mounted_now);

        if mounted_now >= total {
            return;
        }

        // Collect remaining items for incremental mounting across subsequent frames.
        let remaining: Vec<I> = iter.map(|(_, item)| item).collect();

        // Optional single tail spacer to preserve scroll height until complete.
        let spacer = self.estimated_item_height.and_then(|item_h| {
            let spacer_group = target.push_group(cx);
            let spacer_scope = create_child_scope_at(owner_scope, self.place)?;
            let height_sig =
                Signal::new_in_scope(spacer_scope, (total - mounted_now) as f32 * item_h);
            in_scope(spacer_scope, || {
                let mut sub = ChildTarget::region(spacer_group, palette);
                let by = WrittenBy::now();
                Node::added(by)
                    .style(move || {
                        let height = height_sig.get();
                        by.style(TypedStyle::new(), move |s| {
                            s.width_pct(100.0).height_px(height).flex_shrink(0.0)
                        })
                    })
                    .mount(cx, &mut sub);
            });
            Some(TailSpacer {
                group: spacer_group,
                scope: spacer_scope,
                height: height_sig,
                item_h,
            })
        });

        let job = register_frame_job(ProgressiveJob {
            slot: RegionSlot {
                group: items_group,
                palette,
            },
            remaining: RefCell::new(remaining.into_iter()),
            render,
            total,
            budget,
            spacer: Cell::new(spacer),
            state: Rc::clone(&handle.inner),
            _marker: PhantomData,
        });
        if let Some(job) = job {
            job.request_next_frame();
            handle.inner.job.replace(Some(job));
            // The job owns the state its handle points at.
            on_cleanup(move || drop(handle.inner.job.take()));
        }
    }
}

/// Where a job mounts: a region in the surface's [`crate::region::ChildGroupTree`].
#[derive(Clone, Copy)]
struct RegionSlot {
    group: RegionId,
    palette: Option<TokenPaletteId>,
}

impl RegionSlot {
    fn target(&self) -> ChildTarget<'static> {
        ChildTarget::region(self.group, self.palette)
    }
}

/// The node standing in for the items not mounted yet.
#[derive(Clone, Copy)]
struct TailSpacer {
    group: RegionId,
    scope: ScopeId,
    height: Signal<f32>,
    item_h: f32,
}

struct ProgressiveJob<I, V, F> {
    slot: RegionSlot,
    remaining: RefCell<std::vec::IntoIter<I>>,
    render: F,
    total: usize,
    budget: MountBudget,
    spacer: Cell<Option<TailSpacer>>,
    state: Rc<HandleState>,
    _marker: PhantomData<fn() -> V>,
}

impl<I: 'static, V: View + 'static, F: Fn(I, usize) -> V + 'static> FrameJob
    for ProgressiveJob<I, V, F>
{
    fn share(&self) -> FrameShare {
        FrameShare {
            budget_us: self.budget.frame_budget_us,
            max_steps: self.budget.max_items_per_frame,
        }
    }

    fn is_urgent(&self) -> bool {
        self.state.mounted.get() < self.state.sync_floor.get().min(self.total)
    }

    fn step(&self, cx: &mut MountCx<'_>) -> FrameStep {
        let idx = self.state.mounted.get();
        let item = self.remaining.borrow_mut().next();
        if let Some(item) = item {
            (self.render)(item, idx).mount(cx, &mut self.slot.target());
            self.state.mounted.set(idx + 1);
        }
        let left = self.total.saturating_sub(self.state.mounted.get());
        if left > 0 {
            if let Some(spacer) = self.spacer.get() {
                let _ = spacer.height.try_set(left as f32 * spacer.item_h);
            }
            return FrameStep::More;
        }
        if let Some(spacer) = self.spacer.take() {
            cx.dispose_scope(spacer.scope);
            cx.regions.clear_region(spacer.group);
        }
        drop(self.state.job.take());
        FrameStep::Done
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
    place: &'static Location<'static>,
    _marker: PhantomData<fn() -> V>,
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> Deferred<V, F, fn() -> ()> {
    /// Creates a [`Deferred`] view that mounts `render()` on the next frame tick.
    #[track_caller]
    #[inline]
    pub fn new(render: F) -> Self {
        Self {
            render,
            fallback: None,
            budget: None,
            place: Location::caller(),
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
            place: self.place,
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

        let palette = target.token_palette();
        let group = target.push_group(cx);
        let owner_scope = current_scope_id();

        let fallback_scope = self.fallback.and_then(|fallback| {
            let scope = create_child_scope_at(owner_scope, self.place)?;
            in_scope(scope, || {
                let mut sub = ChildTarget::region(group, palette);
                fallback().mount(cx, &mut sub);
            });
            Some(scope)
        });
        let job = register_frame_job(DeferredJob {
            slot: RegionSlot { group, palette },
            fallback_scope: Cell::new(fallback_scope),
            render: Cell::new(Some(self.render)),
            budget_us: budget.frame_budget_us,
        });
        if let Some(job) = job {
            job.request_next_frame();
        }
    }
}

struct DeferredJob<F> {
    slot: RegionSlot,
    fallback_scope: Cell<Option<ScopeId>>,
    render: Cell<Option<F>>,
    budget_us: DurationUs,
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> FrameJob for DeferredJob<F> {
    fn rank(&self) -> FrameRank {
        FrameRank::NearScreen
    }

    fn share(&self) -> FrameShare {
        FrameShare {
            budget_us: self.budget_us,
            max_steps: 1,
        }
    }

    fn step(&self, cx: &mut MountCx<'_>) -> FrameStep {
        if let Some(render) = self.render.take() {
            if let Some(fallback) = self.fallback_scope.take() {
                cx.dispose_scope(fallback);
                cx.regions.clear_region(self.slot.group);
            }
            render().mount(cx, &mut self.slot.target());
        }
        FrameStep::Done
    }
}
