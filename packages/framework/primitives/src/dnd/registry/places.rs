//! Where people see containers and items.
//!
//! The layout says where something lies as if nothing was scrolled, and a pointer says where it is on the surface. So the
//! engine keeps what the layout said, and takes everything that is scrolled around it from that. This way, it does not
//! matter in which order rectangles and scroll positions arrive.

use super::super::engine::{ContainerEntry, DragDropEngine};
use super::super::geometry::{DndContainerId, DndPoint, DndRect};
use super::super::types::{DndEvent, DragInputMode};

/// A container and everything that it is in, from the inside out.
fn outward(containers: &[ContainerEntry], id: Option<DndContainerId>) -> impl Iterator<Item = &ContainerEntry> {
    let entry = |id: DndContainerId| containers.iter().find(|entry| entry.desc.id == id);
    let around = move |inner: &&ContainerEntry| {
        inner.desc.parent_container.filter(|outer| *outer != inner.desc.id).and_then(entry)
    };
    // Nothing is in itself, but an application can say so.
    core::iter::successors(id.and_then(entry), around).take(containers.len())
}

/// How far what is in a container is scrolled: in that, and with everything around it.
pub(in crate::dnd) fn scrolled_in(
    containers: &[ContainerEntry],
    outer: Option<DndPoint>,
    id: Option<DndContainerId>,
) -> DndPoint {
    let scrolled = outward(containers, id).filter_map(|entry| entry.desc.scroll);
    scrolled.fold(outer.unwrap_or_default(), |sum, scroll| sum.add(DndPoint::new(scroll.scroll_x, scroll.scroll_y)))
}

/// The part of something in a container that people see: a container that scrolls shows only some of what is in it.
pub(in crate::dnd) fn seen_in(containers: &[ContainerEntry], id: Option<DndContainerId>, rect: DndRect) -> DndRect {
    let scrollers = outward(containers, id).filter_map(|entry| entry.desc.scroll);
    // One that is lower than its heading shows nothing, and one that was never laid out says nothing about it.
    let shown = scrollers.filter(|scroll| scroll.viewport_rect.is_valid()).map(|scroll| scroll.content_rect());
    shown.fold(rect, DndRect::intersection)
}

impl DndRect {
    fn scrolled(self, by: DndPoint) -> Self {
        self.translated(-by.x, -by.y)
    }
}

impl DragDropEngine {
    /// How far everything around the [`Root`](super::super::Root) is scrolled, or `None` if nobody knows.
    ///
    /// Nobody has to know before people press something. When they learn it afterwards, the item in the hand goes to where
    /// it should have been from the start.
    pub fn set_outer_scroll(&mut self, outer: Option<DndPoint>, now_ms: u64) -> Option<DndEvent> {
        let effective_ms = self.advance_event_ms(now_ms);
        let outer = outer.filter(|outer| outer.is_finite());
        let before = core::mem::replace(&mut self.outer, outer);
        if before == outer {
            return None;
        }
        let moved = before.unwrap_or_default().sub(outer.unwrap_or_default());
        self.activator.item_moved(moved);
        if before.is_none()
            && let Some(active) = &mut self.active
            && active.mode == DragInputMode::Pointer
            && active.origin_laid_out.is_valid()
        {
            active.grab_offset = active.grab_offset.sub(moved);
        }
        self.place_all();
        self.retarget_under_stationary_pointer(effective_ms)
    }

    /// Something was laid out or scrolled, or a container came or went. Where things are only matters while people hold
    /// something, and until then they scroll without any of this work.
    pub(in crate::dnd) fn place_all(&mut self) {
        if self.is_held() {
            self.place_now();
        } else {
            self.is_behind = true;
        }
    }

    /// Items came, went or changed, and nothing has moved.
    pub(super) fn look_again(&mut self) {
        if self.is_held() {
            self.rebuild_caches();
            self.validate_active_target_and_hover();
        } else {
            self.is_behind = true;
        }
    }

    /// Makes up for everything that has changed since people held something the last time.
    pub(in crate::dnd) fn catch_up(&mut self) {
        if core::mem::take(&mut self.is_behind) {
            self.place_now();
        }
    }

    /// Puts everything where people see it.
    fn place_now(&mut self) {
        for at in 0..self.containers.len() {
            let around = self.containers[at].desc.parent_container;
            let scrolled = scrolled_in(&self.containers, self.outer, around);
            let entry = &mut self.containers[at];
            entry.desc.rect = entry.laid_out.scrolled(scrolled);
            let viewport = if entry.viewport.is_valid() { entry.viewport } else { entry.laid_out };
            if let Some(scroll) = &mut entry.desc.scroll {
                scroll.viewport_rect = viewport.scrolled(scrolled);
            }
        }
        // Items of one container mostly come one after the other.
        let mut known = None;
        for item in &mut self.items {
            let container = item.desc.container;
            let scrolled = match known {
                Some((id, scrolled)) if id == container => scrolled,
                _ => scrolled_in(&self.containers, self.outer, Some(container)),
            };
            known = Some((container, scrolled));
            item.desc.rect = item.laid_out.scrolled(scrolled);
        }
        self.rebuild_caches();
        self.validate_active_target_and_hover();
        self.follow_places();
    }

    /// Takes along what belongs to a place: where the item in the hand comes from, where the keys hold it, and where one
    /// that people let go of flies to.
    fn follow_places(&mut self) {
        if let Some(active) = &mut self.active {
            let scrolled = scrolled_in(&self.containers, self.outer, Some(active.origin_container));
            let origin = active.origin_laid_out.scrolled(scrolled);
            if active.mode == DragInputMode::Keyboard {
                active.pointer = match active.target {
                    Some(hit) => hit.rect.center(),
                    None => active.pointer.add(DndPoint::new(origin.x - active.origin_rect.x, origin.y - active.origin_rect.y)),
                };
            }
            active.origin_rect = origin;
        }
        if let Some(settlement) = &mut self.settlement {
            let scrolled = scrolled_in(&self.containers, self.outer, Some(settlement.dest_container));
            let to = settlement.to_laid_out.scrolled(scrolled);
            if core::mem::replace(&mut settlement.to_rect, to) != to && self.settlement_driver.is_flying() {
                self.settlement_driver.retarget(to);
            }
        }
    }

    /// Where people see something that the layout put into a container.
    pub(in crate::dnd) fn place_in(&self, container: DndContainerId, laid_out: DndRect) -> DndRect {
        laid_out.scrolled(scrolled_in(&self.containers, self.outer, Some(container)))
    }

    /// Where the layout would have put something that people see in a container.
    pub(in crate::dnd) fn lay_out_in(&self, container: DndContainerId, seen: DndRect) -> DndRect {
        let scrolled = scrolled_in(&self.containers, self.outer, Some(container));
        seen.translated(scrolled.x, scrolled.y)
    }
}
