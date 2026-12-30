//! Live geometry shared by both kinds of cascading menu. A level owns a single
//! route to its current child, detached when that child closes or unmounts.

use std::{cell::RefCell, rc::Rc};

use nativeview_engine::LayoutRect;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, untrack};

use crate::hover_corridor::{
    CorridorDecision, HoverCorridorController, PointerSample, layout_to_rect,
};
use crate::positioning::Rect;

type Bounds = ReadSignal<Option<LayoutRect>>;

#[derive(Clone, Default)]
pub(crate) struct Branch(Rc<RefCell<Option<Child>>>);

struct Child {
    id: String,
    trigger: Bounds,
    panel: Bounds,
    next: Branch,
}

fn bounds(signal: Bounds) -> Option<Rect> {
    untrack(|| signal.try_with(|rect| *rect))
        .ok()
        .flatten()
        .map(layout_to_rect)
}

impl Branch {
    pub(crate) fn attach(&self, id: String, trigger: Bounds, panel: Bounds, next: &Self) {
        *self.0.borrow_mut() = Some(Child {
            id,
            trigger,
            panel,
            next: next.clone(),
        });
    }

    /// Cleanup for the old sibling may run after the next sibling has opened.
    pub(crate) fn detach(&self, id: &str) -> bool {
        self.0
            .borrow_mut()
            .take_if(|child| child.id == id)
            .is_some()
    }

    pub(crate) fn arm(
        &self,
        corridor: HoverCorridorController,
        open: LocalSignal<Option<String>>,
        id: &str,
        sample: PointerSample,
        commit: Callback<()>,
    ) {
        if open
            .try_with_untracked(|current| current.as_deref() == Some(id))
            .unwrap_or(false)
        {
            let (trigger, panel) = self.rects();
            corridor.arm(sample, trigger, panel, commit);
        }
    }

    fn rects(&self) -> (Option<Rect>, Option<Rect>) {
        let child = self.0.borrow();
        let Some(child) = child.as_ref() else {
            return (None, None);
        };
        (bounds(child.trigger), bounds(child.panel))
    }

    fn collect(&self, rects: &mut [Rect]) -> usize {
        let child = self.0.borrow();
        let Some(child) = child.as_ref() else {
            return 0;
        };
        let Some((head, tail)) = rects.split_first_mut() else {
            return 0;
        };
        let Some(panel) = bounds(child.panel) else {
            return 0;
        };
        *head = panel;
        1 + child.next.collect(tail)
    }

    pub(crate) fn motion<T>(
        &self,
        corridor: HoverCorridorController,
        sample: PointerSample,
        pending: &RefCell<Option<T>>,
        commit: Callback<()>,
    ) {
        let (trigger, panel) = self.rects();
        let mut rects = [Rect::default(); 8];
        let count = self
            .0
            .borrow()
            .as_ref()
            .map_or(0, |child| child.next.collect(&mut rects));
        match corridor.on_pointer_move(sample, trigger, panel, &rects[..count], commit) {
            CorridorDecision::Hold { .. } => {}
            CorridorDecision::InsideTarget => {
                pending.borrow_mut().take();
            }
            CorridorDecision::CommitNow | CorridorDecision::Inactive => {
                let _ = commit.try_call(());
            }
        }
    }
}
