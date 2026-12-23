//! Mounted slots shared by every virtualized view: where a slot is ([`SlotBinding::assigned`])
//! and whose content it shows ([`SlotBinding::shown`]). The engine moves a slot in the frame that
//! scrolls it; its content follows within the surface's frame budget
//! ([`crate::ContentRebind::Stale`]) or in the same frame ([`crate::ContentRebind::Immediate`]).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_reactive::{LocalSignal, StoredValue, batch, untrack};
use nativeview_view::{
    AnyView, FrameJob, FrameJobHandle, FrameRank, FrameShare, FrameStep, IntoAnyView, Match,
    MountCx, Node, create_deferred_effect, register_frame_job,
};

use crate::estimator::ItemType;
use crate::recycle::{
    AssignedSlot, ContentRebind, RecycleMode, RenderStack, SlotId, SlotRequest,
};

/// The part of a frame content rebinding may use. Half of a 120 Hz frame: the rest goes to
/// moving slots, style, layout, and paint.
const REBIND_SHARE: FrameShare = FrameShare { budget_us: 4_000, max_steps: 1 };

/// Values by [`SlotId`], sorted.
struct SlotTable<S>(Vec<(SlotId, S)>);

impl<S: Copy> SlotTable<S> {
    fn with_capacity(capacity: usize) -> Self {
        Self(Vec::with_capacity(capacity))
    }

    fn get(&self, id: SlotId) -> Option<S> {
        let at = self.0.binary_search_by_key(&id, |&(i, _)| i).ok()?;
        Some(self.0[at].1)
    }

    fn insert(&mut self, id: SlotId, slot: S) {
        match self.0.binary_search_by_key(&id, |&(i, _)| i) {
            Ok(at) => self.0[at].1 = slot,
            Err(at) => self.0.insert(at, (id, slot)),
        }
    }

    fn remove(&mut self, id: SlotId) {
        if let Ok(at) = self.0.binary_search_by_key(&id, |&(i, _)| i) {
            self.0.remove(at);
        }
    }
}

/// The slots of one list of items: who holds which item, their signals, and their node order.
pub(crate) struct SlotSet<K, S> {
    stack: RenderStack<K>,
    slots: SlotTable<S>,
    pooled: Vec<SlotId>,
    /// `(slot, position in the active slots)`, sorted.
    by_slot: Vec<(SlotId, usize)>,
    live: Vec<SlotId>,
    placed: Vec<bool>,
    order: Vec<SlotId>,
    recycles: bool,
}

/// Signals that know which item a slot shows.
pub(crate) trait Slot<K: 'static>: Copy {
    fn binding(&self) -> SlotBinding<K>;
}

impl<K: Copy + Ord + 'static, S: Slot<K>> SlotSet<K, S> {
    pub(crate) fn new(mode: RecycleMode, capacity: usize) -> Self {
        let mut stack = RenderStack::with_capacity(mode, capacity);
        stack.register_item_type(ItemType::DEFAULT);
        Self {
            stack,
            slots: SlotTable::with_capacity(capacity),
            pooled: Vec::with_capacity(capacity),
            by_slot: Vec::with_capacity(capacity),
            live: Vec::with_capacity(capacity),
            placed: Vec::with_capacity(capacity),
            order: Vec::with_capacity(capacity),
            recycles: matches!(mode, RecycleMode::Recycled(_)),
        }
    }

    /// Assigns `requests` to slots; see [`RenderStack::sync_requests`].
    ///
    /// Node order is what Tab and screen readers follow, so it matches the visual order. While
    /// `positioned_scroll` (a scroll of absolutely positioned slots) runs, recycled slots keep
    /// their node: moving one in the document costs more than moving it on screen. The next
    /// assignment after the scroll restores the order.
    pub(crate) fn assign(
        &mut self,
        requests: impl Iterator<Item = SlotRequest<K>>,
        affinity: impl Fn(K, K) -> u8,
        positioned_scroll: bool,
    ) {
        let slots = &self.slots;
        self.stack.sync_requests(
            requests,
            |id| slots.get(id).and_then(|slot| untrack(|| slot.binding().shown.get())),
            affinity,
        );
        self.by_slot.clear();
        self.by_slot
            .extend(self.stack.active_slots().iter().enumerate().map(|(pos, slot)| (slot.slot_id, pos)));
        self.by_slot.sort_unstable();
        self.pooled.clear();
        self.stack.collect_pooled_ids(&mut self.pooled);
        let ids = self
            .stack
            .active_slots()
            .iter()
            .map(|slot| slot.slot_id)
            .chain(self.pooled.iter().copied());
        if !(positioned_scroll && self.recycles) {
            self.order.clear();
            self.order.extend(ids);
            return;
        }
        // Slots that stay keep their place, new ones go last.
        self.live.clear();
        self.live.extend(ids);
        self.live.sort_unstable();
        self.placed.clear();
        self.placed.resize(self.live.len(), false);
        let (live, placed) = (&self.live, &mut self.placed);
        self.order.retain(|id| live.binary_search(id).is_ok_and(|at| !core::mem::replace(&mut placed[at], true)));
        self.order.extend(live.iter().zip(placed.iter()).filter(|&(_, &placed)| !placed).map(|(&id, _)| id));
    }

    /// Slots holding an item, in request order.
    pub(crate) fn active(&self) -> &[AssignedSlot<K>] {
        self.stack.active_slots()
    }

    pub(crate) fn active_slot(&self, id: SlotId) -> Option<&AssignedSlot<K>> {
        let at = self.by_slot.binary_search_by_key(&id, |&(slot, _)| slot).ok()?;
        self.active().get(self.by_slot[at].1)
    }

    pub(crate) fn pooled_meta(&self, id: SlotId) -> Option<(ItemType, u32)> {
        self.stack.pooled_slot_meta(id)
    }

    /// Mounted slots in node order.
    pub(crate) fn order(&self) -> &[SlotId] {
        &self.order
    }

    /// Signals of the mounted slots without an item.
    pub(crate) fn pooled(&self) -> impl Iterator<Item = S> + '_ {
        self.pooled.iter().filter_map(|&id| self.slots.get(id))
    }

    /// Signals of a mounted slot.
    pub(crate) fn get(&self, id: SlotId) -> Option<S> {
        self.slots.get(id)
    }

    pub(crate) fn mounted(&mut self, id: SlotId, slot: S) {
        self.slots.insert(id, slot);
    }

    pub(crate) fn unmounted(&mut self, id: SlotId) {
        self.slots.remove(id);
    }
}

/// Writes `sig` only when `next` differs.
#[inline]
pub(crate) fn set_if_changed<T: PartialEq + Copy + 'static>(sig: LocalSignal<T>, next: T) {
    if untrack(|| sig.get()) != next {
        sig.set(next);
    }
}

/// Which item a slot holds and which one its content belongs to.
#[derive(Debug)]
pub(crate) struct SlotBinding<K: 'static> {
    /// The item whose place the slot takes; `None` while the slot is pooled and hidden.
    pub assigned: LocalSignal<Option<K>>,
    /// The item whose content is mounted.
    pub shown: LocalSignal<Option<K>>,
    /// The slot's place intersects the viewport.
    pub on_screen: StoredValue<bool>,
    /// The shown item may not lag: its index is no longer known.
    pub must_show: StoredValue<bool>,
}

impl<K> Clone for SlotBinding<K> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K> Copy for SlotBinding<K> {}

impl<K: Copy + PartialEq + 'static> SlotBinding<K> {
    pub(crate) fn new(assigned: Option<K>) -> Self {
        Self {
            assigned: LocalSignal::new(assigned),
            shown: LocalSignal::new(assigned),
            on_screen: StoredValue::new(true),
            must_show: StoredValue::new(false),
        }
    }

    /// The content belongs to another item than the one whose place the slot takes.
    pub(crate) fn is_stale(self) -> bool {
        untrack(|| self.assigned.get() != self.shown.get())
    }

    /// Mounts `render(item)` for the shown item and calls `on_show(item)` right before the content
    /// changes. A pooled slot gives its content up, so no hidden row keeps running.
    pub(crate) fn content(
        self,
        mode: RecycleMode,
        render: impl Fn(K) -> AnyView + 'static,
        on_show: impl Fn(K) + 'static,
    ) -> AnyView {
        let RecycleMode::Recycled(cfg) = mode else {
            // A keyed slot lives and dies with its item.
            return match untrack(|| self.shown.get()) {
                Some(item) => render(item),
                None => Node::new().into_any_view(),
            };
        };
        self.follow(cfg.rebind, false, on_show);
        Match::new(
            move || self.shown.get(),
            move |item: &Option<K>| match *item {
                Some(item) => render(item),
                None => AnyView::new(()),
            },
        )
        .into_any_view()
    }

    /// Makes [`Self::shown`] follow [`Self::assigned`]. `keep_pooled` leaves the last item's
    /// content in a pooled slot.
    pub(crate) fn follow(
        self,
        rebind: ContentRebind,
        keep_pooled: bool,
        on_show: impl Fn(K) + 'static,
    ) {
        create_deferred_effect(
            move || match self.assigned.get() {
                None if keep_pooled => untrack(|| self.shown.get()),
                assigned => assigned,
            },
            REBIND_SHARE,
            move || match untrack(|| self.assigned.get()) {
                None => FrameRank::Background,
                Some(_) if self.on_screen.with(|on| *on) => FrameRank::OnScreen,
                Some(_) => FrameRank::NearScreen,
            },
            move || {
                rebind == ContentRebind::Immediate
                    || self.must_show.with(|must| *must)
                    || untrack(|| self.assigned.get().is_some() && self.shown.get().is_none())
            },
            move |&next| {
                batch(|| {
                    if let Some(item) = next {
                        on_show(item);
                    }
                    self.shown.set(next);
                    self.must_show.with_mut(|must| *must = false);
                });
            },
        );
    }
}

struct Measure<K: 'static, R> {
    binding: SlotBinding<K>,
    last: Cell<Option<(f32, f32)>>,
    /// The shown item has not reported a size since it was bound.
    owed: Cell<bool>,
    report: R,
}

struct MeasureJob<K: 'static, R>(Rc<Measure<K, R>>);

impl<K: Copy + PartialEq + 'static, R: Fn(K, f32, f32)> FrameJob for MeasureJob<K, R> {
    fn share(&self) -> FrameShare {
        FrameShare { budget_us: u64::MAX, max_steps: 1 }
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        let m = &*self.0;
        if m.owed.get()
            && !m.binding.is_stale()
            && let Some(item) = untrack(|| m.binding.shown.get())
            && let Some((w, h)) = m.last.get()
        {
            m.owed.set(false);
            (m.report)(item, w, h);
        }
        FrameStep::Done
    }
}

/// Attributes the sizes a slot reports to the item it shows.
///
/// Hosts report a size only when it changes, so an item bound into a slot that already has its
/// size would never be measured: `report` gets the slot's last size one frame after the bind when
/// no event came.
pub(crate) struct SlotMeasure<K: 'static, R> {
    measure: Rc<Measure<K, R>>,
    job: Option<FrameJobHandle>,
}

impl<K: 'static, R> Clone for SlotMeasure<K, R> {
    fn clone(&self) -> Self {
        Self { measure: Rc::clone(&self.measure), job: self.job.clone() }
    }
}

impl<K: Copy + PartialEq + 'static, R: Fn(K, f32, f32) + 'static> SlotMeasure<K, R> {
    pub(crate) fn new(binding: SlotBinding<K>, report: R) -> Self {
        let measure = Rc::new(Measure {
            binding,
            last: Cell::new(None),
            owed: Cell::new(false),
            report,
        });
        let job = register_frame_job(MeasureJob(Rc::clone(&measure)));
        Self { measure, job }
    }

    /// The slot now shows another item.
    pub(crate) fn rebound(&self) {
        self.measure.owed.set(true);
        if let Some(job) = &self.job {
            job.request_next_frame();
        }
    }

    /// A size the host reported. Returns the item it belongs to, or `None` while the slot shows
    /// another item than it is placed for and is held at that item's size.
    pub(crate) fn sized(&self, width: f32, height: f32) -> Option<K> {
        self.measure.last.set(Some((width, height)));
        if self.measure.binding.is_stale() {
            return None;
        }
        self.measure.owed.set(false);
        untrack(|| self.measure.binding.shown.get())
    }
}

/// How long a scroll container has to rest before its scroll counts as over. Not every browser
/// reports the end of a scroll that snaps to nothing.
const SETTLE_MS: u32 = 150;

struct Settle(Box<dyn Fn()>);

impl FrameJob for Settle {
    fn share(&self) -> FrameShare {
        FrameShare { budget_us: u64::MAX, max_steps: 1 }
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        (self.0)();
        FrameStep::Done
    }
}

/// Returns the function to call on every scroll event; `settled` runs once they stop.
pub(crate) fn on_scroll_settled(settled: impl Fn() + 'static) -> impl Fn() {
    let job = register_frame_job(Settle(Box::new(settled)));
    move || {
        if let Some(job) = &job {
            job.request_after(SETTLE_MS);
        }
    }
}
