//! Attributes the sizes of slots to the items they show.
//!
//! Hosts report a node's size only when it changes. An item bound into a slot that already has its
//! size would never be measured, and no report within a frame does not mean that: a browser can run
//! a frame between a commit and its layout. [`LayoutMark`] tells the two apart.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::ValidatedEvent;
use nativeview_reactive::{LocalSignal, ReadSignal, StoredValue, create_effect, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{PointerEvents, Position};
use nativeview_view::{
    AnyView, EventCx, FrameJob, FrameJobHandle, FrameRank, FrameShare, FrameStep, IntoAnyView, MountCx, Node,
    register_frame_job, table_effect,
};

/// Sizes the mark cycles through. More than commits can be on their way to a layout.
const MARKS: u32 = 64;

/// Waits for a layout to learn its size.
trait Owes {
    /// The commit whose layout decides.
    fn since(&self) -> u32;
    /// That layout is done and every size it changed was reported.
    fn settle(&self);
}

#[derive(Default)]
struct MarkState {
    /// The last commit whose layout was reported.
    laid_out: Cell<u32>,
    waiting: RefCell<Vec<Rc<dyn Owes>>>,
}

struct SettleJob(Rc<MarkState>);

impl FrameJob for SettleJob {
    fn share(&self) -> FrameShare {
        FrameShare { budget_us: nativeview_abi::DurationUs(u64::MAX), max_steps: 1 }
    }

    fn is_urgent(&self) -> bool {
        true
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        let laid_out = self.0.laid_out.get();
        let mut i = 0;
        loop {
            // Settling runs app callbacks: the list is not borrowed then.
            let next = {
                let mut waiting = self.0.waiting.borrow_mut();
                while waiting.get(i).is_some_and(|w| w.since() > laid_out) {
                    i += 1;
                }
                (i < waiting.len()).then(|| waiting.swap_remove(i))
            };
            match next {
                Some(owes) => owes.settle(),
                None => return FrameStep::Done,
            }
        }
    }
}

/// Moves the mark on once the rows of a commit are bound. Each of them is flushed on its own, so
/// this cannot be left to the first one.
struct AdvanceJob(LocalSignal<u32>);

impl FrameJob for AdvanceJob {
    fn share(&self) -> FrameShare {
        FrameShare { budget_us: nativeview_abi::DurationUs(u64::MAX), max_steps: 1 }
    }

    fn rank(&self) -> FrameRank {
        FrameRank::Background
    }

    fn is_urgent(&self) -> bool {
        true
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        self.0.set(untrack(|| self.0.get()) + 1);
        FrameStep::Done
    }
}

/// An invisible node per view whose size changes with every commit that binds items. Its report
/// comes with, or after, all others of the same layout.
#[derive(Clone, Copy)]
pub(crate) struct LayoutMark {
    commit: LocalSignal<u32>,
    state: StoredValue<Rc<MarkState>>,
    /// The length of the viewport across the rows. Sizes that were measured for another one are void.
    across: Option<ReadSignal<f32>>,
    settle: StoredValue<Option<FrameJobHandle>>,
    advance: StoredValue<Option<FrameJobHandle>>,
}

impl LayoutMark {
    pub(crate) fn new(across: Option<ReadSignal<f32>>) -> Self {
        let state = Rc::<MarkState>::default();
        let commit = LocalSignal::new(0);
        Self {
            commit,
            across,
            settle: StoredValue::new(register_frame_job(SettleJob(Rc::clone(&state)))),
            advance: StoredValue::new(register_frame_job(AdvanceJob(commit))),
            state: StoredValue::new(state),
        }
    }

    /// The length that the sizes are measured for. It counts as it is where it makes no difference.
    fn across(self) -> f32 {
        self.across.map_or(0.0, ReadSignal::get)
    }

    /// The commit in the making. Everything bound before it shares it.
    fn next_commit(self) -> u32 {
        if let Some(job) = self.advance.with(Clone::clone) {
            job.request();
        }
        untrack(|| self.commit.get()) + 1
    }

    /// The node, for a place next to the rows.
    pub(crate) fn node(self) -> AnyView {
        Node::new()
            .style(move || {
                TypedStyle::new()
                    .position(Position::Absolute)
                    .inset_top_px(0.0)
                    .inset_left_px(0.0)
                    .width_px((self.commit.get() % MARKS + 1) as f32)
                    .height_px(1.0)
                    .pointer_events(PointerEvents::None)
            })
            .on_resize(move |cx| {
                let mark = cx.event().width().round() as u32;
                // A view that is not displayed reports every node as empty.
                if !(1..=MARKS).contains(&mark) {
                    return;
                }
                let commit = untrack(|| self.commit.get());
                let behind = (commit % MARKS + 1 + MARKS - mark) % MARKS;
                let laid_out = commit.saturating_sub(behind);
                self.state.with(|state| state.laid_out.set(state.laid_out.get().max(laid_out)));
                // In this reconcile, so after the other sizes of the batch.
                if let Some(job) = self.settle.with(Clone::clone) {
                    job.request();
                }
            })
            .into_any_view()
    }
}

struct Measured<T: 'static, S, R> {
    subject: S,
    report: R,
    /// What the slot showed in the last commit.
    committed: RefCell<Option<T>>,
    last: Cell<Option<(f32, f32)>>,
    /// What was measured last, and across which length.
    measured: RefCell<Option<(T, f32)>>,
    mark: LayoutMark,
    owed: Cell<bool>,
    since: Cell<u32>,
    /// The length across at the last look.
    across: Cell<f32>,
}

impl<T, S, R> Measured<T, S, R>
where
    T: Clone + PartialEq + 'static,
    S: Fn() -> Option<T>,
{
    /// The subject whose layout the last reported size is.
    fn laid_out(&self) -> Option<T> {
        untrack(|| (self.subject)()).filter(|now| self.committed.borrow().as_ref() == Some(now))
    }

    fn measure(&self, subject: &T, size: Size<'_, '_, '_>)
    where
        R: Fn(&T, Size<'_, '_, '_>),
    {
        self.owed.set(false);
        *self.measured.borrow_mut() = Some((subject.clone(), untrack(|| self.mark.across())));
        (self.report)(subject, size);
    }
}

impl<T, S, R> Owes for Measured<T, S, R>
where
    T: Clone + PartialEq + 'static,
    S: Fn() -> Option<T> + 'static,
    R: Fn(&T, Size<'_, '_, '_>) + 'static,
{
    fn since(&self) -> u32 {
        self.since.get()
    }

    fn settle(&self) {
        if self.owed.replace(false)
            && let Some(subject) = self.laid_out()
            && let Some((width, height)) = self.last.get()
        {
            self.measure(&subject, Size { width, height, cx: None });
        }
    }
}

/// A slot's size, with the event that reported it if one did.
pub(crate) struct Size<'a, 'b, 'c> {
    pub width: f32,
    pub height: f32,
    pub cx: Option<&'a mut EventCx<'b, ValidatedEvent<'c>>>,
}

impl Size<'_, '_, '_> {
    pub(crate) fn now_ms(&self) -> u64 {
        self.cx.as_ref().map_or(0, |cx| cx.event().timestamp().0 / 1_000)
    }

    /// Runs the hook after the event's batch. `false` outside one.
    pub(crate) fn mark_post_dispatch(self, id: nativeview_view::PostDispatchHookId) -> bool {
        self.cx.is_some_and(|cx| cx.mark_post_dispatch(id))
    }
}

/// Reports the size of `slot` for every `subject` it takes on, once it is laid out with it and
/// whenever it changes. No subject means that the size is not the size of what the slot shows.
pub(crate) fn measured<T: Clone + PartialEq + 'static>(
    slot: Node,
    mark: LayoutMark,
    subject: impl Fn() -> Option<T> + Clone + 'static,
    report: impl Fn(&T, Size<'_, '_, '_>) + 'static,
) -> Node {
    let measured = Rc::new(Measured {
        committed: RefCell::new(None),
        last: Cell::new(None),
        measured: RefCell::new(None),
        mark,
        owed: Cell::new(false),
        since: Cell::new(0),
        across: Cell::new(untrack(|| mark.across())),
        subject: subject.clone(),
        report,
    });
    let (bound, commits) = (Rc::clone(&measured), subject.clone());
    create_effect(move || {
        let across = mark.across();
        let Some(now) = subject() else { return };
        // A node that keeps its size in another width reports nothing by itself. The others just did.
        let is_resize = bound.across.replace(across) != across;
        if is_resize && *bound.measured.borrow() == Some((now, across)) {
            return;
        }
        bound.since.set(mark.next_commit());
        if !bound.owed.replace(true) {
            let owes: Rc<dyn Owes> = Rc::<Measured<_, _, _>>::clone(&bound);
            mark.state.with(|state| {
                let mut waiting = state.waiting.borrow_mut();
                // Still listed when an event settled it before its layout was reported.
                if !waiting.iter().any(|w| Rc::ptr_eq(w, &owes)) {
                    waiting.push(owes);
                }
            });
        }
    });
    // A slot that leaves while it waits takes its signals with it.
    let gone = Rc::clone(&measured);
    on_cleanup(move || {
        let owes: Rc<dyn Owes> = gone;
        let _ = mark.state.try_with(|state| state.waiting.borrow_mut().retain(|w| !Rc::ptr_eq(w, &owes)));
    });
    let committed = Rc::clone(&measured);
    slot.with(table_effect(commits, move |_, _, now: &Option<T>| {
        committed.committed.borrow_mut().clone_from(now);
    }))
    .on_resize(move |cx| {
        let (width, height) = (cx.event().width(), cx.event().height());
        measured.last.set(Some((width, height)));
        if let Some(subject) = measured.laid_out() {
            measured.measure(&subject, Size { width, height, cx: Some(cx) });
        }
    })
}
