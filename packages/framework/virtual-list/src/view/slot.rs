//! Mounted slots shared by every virtualized view: where a slot is ([`SlotBinding::assigned`])
//! and whose content it shows ([`SlotBinding::shown`]). The engine moves a slot in the frame that
//! scrolls it; its content follows in the same frame
//! ([`crate::RowContent::Exact`]) or within the surface's frame budget.

use std::rc::Rc;

use nativeview_reactive::{LocalSignal, StoredValue, batch, create_effect, untrack};
use nativeview_view::{
    AnyView, FrameJob, FrameRank, FrameShare, FrameStep, IntoAnyView, Match, MountCx,
    create_deferred_effect, register_frame_job,
};

use crate::estimator::ItemType;
use crate::recycle::{
    AssignedSlot, RecyclePoolConfig, RenderStack, SlotId, SlotRequest,
};
use crate::view::rendering::RowContent;

/// The part of a frame content rebinding may use. Half of a 120 Hz frame: the rest goes to
/// moving slots, style, layout, and paint.
const REBIND_SHARE: FrameShare = FrameShare { budget_us: nativeview_abi::DurationUs(4_000), max_steps: 1 };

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
}

/// Signals that know which item a slot shows.
pub(crate) trait Slot<K: 'static>: Copy {
    fn binding(&self) -> SlotBinding<K>;
}

impl<K: Copy + Ord + 'static, S: Slot<K>> SlotSet<K, S> {
    pub(crate) fn new(capacity: usize) -> Self {
        let mut stack = RenderStack::with_capacity(RecyclePoolConfig::default(), capacity);
        stack.register_item_type(ItemType::DEFAULT);
        Self {
            stack,
            slots: SlotTable::with_capacity(capacity),
            pooled: Vec::with_capacity(capacity),
            by_slot: Vec::with_capacity(capacity),
            live: Vec::with_capacity(capacity),
            placed: Vec::with_capacity(capacity),
            order: Vec::with_capacity(capacity),
        }
    }

    /// Assigns `requests` to slots; see [`RenderStack::sync_requests`].
    ///
    /// Node order is what Tab and screen readers follow, so it matches the visual order. While
    /// `positioned_scroll` (a scroll of absolutely positioned slots) runs, slots keep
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
        if !positioned_scroll {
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

    /// Keeps the slot of an item for it, see [`RenderStack::keep`].
    pub(crate) const fn keep(&mut self, key: Option<K>) {
        self.stack.keep(key);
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
    /// The item whose placeholder stands in for the content.
    pub placeholder: LocalSignal<Option<K>>,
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

/// What a slot's content is made of.
pub(crate) struct SlotContent<R, P, H, S> {
    pub mode: RowContent,
    /// Mounts an item's content.
    pub render: R,
    /// Mounts an item's placeholder.
    pub placeholder: P,
    /// Whether an item has a placeholder.
    pub has_placeholder: H,
    /// Runs right before the slot shows an item, or its placeholder (`true`).
    pub on_show: S,
}

impl<K: Copy + PartialEq + 'static> SlotBinding<K> {
    pub(crate) fn new(assigned: Option<K>) -> Self {
        Self {
            assigned: LocalSignal::new(assigned),
            shown: LocalSignal::new(assigned),
            placeholder: LocalSignal::new(None),
            on_screen: StoredValue::new(true),
            must_show: StoredValue::new(false),
        }
    }

    /// The content belongs to another item than the one whose place the slot takes.
    pub(crate) fn is_stale(self) -> bool {
        untrack(|| self.assigned.get() != self.shown.get())
    }

    /// The item the slot presents, by its content or its placeholder.
    pub(crate) fn presented(self) -> Option<K> {
        self.placeholder.get().or_else(|| self.shown.get())
    }

    /// Mounts what the slot presents. A pooled slot gives its content up, so no hidden row keeps
    /// running.
    pub(crate) fn content<R, P, H, S>(self, content: SlotContent<R, P, H, S>) -> AnyView
    where
        R: Fn(K) -> AnyView + 'static,
        P: Fn(K) -> AnyView + 'static,
        H: Fn(K) -> bool + 'static,
        S: Fn(K, bool) + 'static,
    {
        let SlotContent { mode, render, placeholder, has_placeholder, on_show } = content;
        let waits = move |item| mode == RowContent::Placeholder && has_placeholder(item);
        self.follow(mode, false, waits, on_show);
        Match::new(
            move || (self.placeholder.get(), self.shown.get()),
            move |&(waiting, shown): &(Option<K>, Option<K>)| match (waiting, shown) {
                (Some(item), _) => placeholder(item),
                (None, Some(item)) => render(item),
                (None, None) => AnyView::new(()),
            },
        )
        .into_any_view()
    }

    /// Makes [`Self::shown`] follow [`Self::assigned`]. `keep_pooled` leaves the last item's
    /// content in a pooled slot, and an item that `waits` is presented by its placeholder until its turn.
    pub(crate) fn follow(
        self,
        mode: RowContent,
        keep_pooled: bool,
        waits: impl Fn(K) -> bool + 'static,
        on_show: impl Fn(K, bool) + 'static,
    ) {
        let on_show = Rc::new(on_show);
        let waits = Rc::new(waits);
        // How often the content was taken down. Then the slot has nothing mounted, also when it
        // returns to the item it had.
        let taken_down = LocalSignal::new(0u32);
        // Presents an item by its placeholder. That takes the slot's old content down.
        let wait_for = {
            let (on_show, waits) = (Rc::clone(&on_show), Rc::clone(&waits));
            move |item: K| {
                if waits(item) && untrack(|| self.placeholder.get()) != Some(item) {
                    batch(|| {
                        on_show(item, true);
                        self.placeholder.set(Some(item));
                        self.shown.set(None);
                        taken_down.set(untrack(|| taken_down.get()) + 1);
                    });
                }
            }
        };
        let wait_for = Rc::new(wait_for);
        if mode == RowContent::Placeholder {
            // The slot moved on while it waited.
            let wait_for = Rc::clone(&wait_for);
            create_effect(move || {
                if let (Some(_), Some(item)) = (self.placeholder.get(), self.assigned.get()) {
                    untrack(|| wait_for(item));
                }
            });
        }
        create_deferred_effect(
            move || {
                let item = match self.assigned.get() {
                    None if keep_pooled => untrack(|| self.shown.get()),
                    assigned => assigned,
                };
                (item, taken_down.get())
            },
            REBIND_SHARE,
            move || match untrack(|| self.assigned.get()) {
                None => FrameRank::Background,
                Some(_) if self.on_screen.with(|on| *on) => FrameRank::OnScreen,
                Some(_) => FrameRank::NearScreen,
            },
            move || {
                !mode.may_wait()
                    || self.must_show.with(|must| *must)
                    // Nothing is on screen that could stay there.
                    || untrack(|| {
                        self.shown.get().is_none() && self.assigned.get().is_some_and(|item| !waits(item))
                    })
            },
            move || {
                if self.is_stale()
                    && let Some(item) = untrack(|| self.assigned.get())
                {
                    wait_for(item);
                }
            },
            move |&(next, _)| {
                batch(|| {
                    if untrack(|| self.shown.get()) != next {
                        if let Some(item) = next {
                            on_show(item, false);
                        }
                        self.shown.set(next);
                    }
                    set_if_changed(self.placeholder, None);
                    self.must_show.with_mut(|must| *must = false);
                });
            },
        );
    }

    /// The item whose own content the slot shows at its own place. Only then is the slot's size
    /// the item's size.
    pub(crate) fn settled(self) -> Option<K> {
        let shown = self.shown.get();
        shown.filter(|_| self.assigned.get() == shown)
    }
}

/// How long a scroll container has to rest before its scroll counts as over. Not every browser
/// reports the end of a scroll that snaps to nothing.
pub(crate) const SETTLE_MS: u32 = 150;

struct Settle(Box<dyn Fn()>);

impl FrameJob for Settle {
    fn share(&self) -> FrameShare {
        FrameShare { budget_us: nativeview_abi::DurationUs(u64::MAX), max_steps: 1 }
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
