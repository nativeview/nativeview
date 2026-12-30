//! Per-`pointerId` browser pointer-capture slots (`setPointerCapture` targets), one per active
//! pointer up to the core `PointerTable` capacity, plus the capture owners' cached client rects.
//!
//! Generic over the element handle so the bookkeeping is tested natively; the `wasm32` pointer
//! listeners store `web_sys::Element`s. A rect is measured once per capture owner and reused for
//! every 120 Hz `pointermove` norm until a capture-phase window `scroll` / `resize` bumps the
//! shared epoch ([`CaptureSlots::rect_epoch`]), so mid-drag scrolling re-measures lazily.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::runtime::MAX_ACTIVE_POINTERS;
use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;

/// One pointer's capture: its owner node and DOM element.
pub struct CaptureSlot<E> {
    pub pointer_id: i32,
    pub node_id: NodeId,
    pub element: E,
    /// A gesture took this finger or pen: the browser must not scroll with it any more.
    pub is_claimed: bool,
    rect: Cell<Option<(u32, LayoutRect)>>,
}

/// The live captures, at most [`MAX_ACTIVE_POINTERS`] (allocated once).
pub struct CaptureSlots<E> {
    slots: Vec<CaptureSlot<E>>,
    epoch: Rc<Cell<u32>>,
}

impl<E> Default for CaptureSlots<E> {
    fn default() -> Self {
        Self { slots: Vec::with_capacity(MAX_ACTIVE_POINTERS), epoch: Rc::new(Cell::new(0)) }
    }
}

impl<E> CaptureSlots<E> {
    /// The rect epoch; bumping it invalidates every cached capture-owner rect.
    pub fn rect_epoch(&self) -> Rc<Cell<u32>> {
        Rc::clone(&self.epoch)
    }

    pub fn get(&self, pointer_id: i32) -> Option<&CaptureSlot<E>> {
        self.slots.iter().find(|s| s.pointer_id == pointer_id)
    }

    /// The capture owner of `pointer_id`.
    pub fn node_of(&self, pointer_id: i32) -> Option<NodeId> {
        self.get(pointer_id).map(|s| s.node_id)
    }

    /// Records `pointer_id`'s capture by `node_id`, returning the slot it replaced. A new pointer
    /// beyond [`MAX_ACTIVE_POINTERS`] is refused (`Err` hands the element back).
    pub fn begin(
        &mut self,
        pointer_id: i32,
        node_id: NodeId,
        element: E,
        is_claimed: bool,
    ) -> Result<Option<CaptureSlot<E>>, E> {
        let slot = CaptureSlot { pointer_id, node_id, element, is_claimed, rect: Cell::new(None) };
        if let Some(i) = self.slots.iter().position(|s| s.pointer_id == pointer_id) {
            return Ok(Some(std::mem::replace(&mut self.slots[i], slot)));
        }
        if self.slots.len() == MAX_ACTIVE_POINTERS {
            return Err(slot.element);
        }
        self.slots.push(slot);
        Ok(None)
    }

    /// Whether a gesture took a finger or a pen. A `TouchEvent` does not say which pointers it is about.
    pub fn has_claimed(&self) -> bool {
        self.slots.iter().any(|slot| slot.is_claimed)
    }

    /// Ends `pointer_id`'s capture.
    pub fn end(&mut self, pointer_id: i32) -> Option<CaptureSlot<E>> {
        let i = self.slots.iter().position(|s| s.pointer_id == pointer_id)?;
        Some(self.slots.swap_remove(i))
    }

    /// Ends every capture `keep` rejects, handing each to `ended`.
    pub fn retain(&mut self, mut keep: impl FnMut(&CaptureSlot<E>) -> bool, mut ended: impl FnMut(CaptureSlot<E>)) {
        let mut i = 0;
        while i < self.slots.len() {
            if keep(&self.slots[i]) {
                i += 1;
            } else {
                ended(self.slots.swap_remove(i));
            }
        }
    }

    /// The capture owner's rect: cached for the current epoch, else `measure`d and cached.
    pub fn owner_rect(&self, slot: &CaptureSlot<E>, measure: impl FnOnce(&E) -> LayoutRect) -> LayoutRect {
        let epoch = self.epoch.get();
        if let Some((at, rect)) = slot.rect.get()
            && at == epoch
        {
            return rect;
        }
        let rect = measure(&slot.element);
        slot.rect.set(Some((epoch, rect)));
        rect
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32) -> LayoutRect {
        LayoutRect { x, y: 0.0, width: 10.0, height: 10.0 }
    }

    #[test]
    fn slots_are_per_pointer_bounded_and_replace_in_place() {
        let mut slots = CaptureSlots::<u8>::default();
        for id in 0..MAX_ACTIVE_POINTERS as i32 {
            assert!(matches!(slots.begin(id, NodeId::new(id as u32 + 2, 0), id as u8, false), Ok(None)));
        }
        assert!(matches!(slots.begin(99, NodeId::new(50, 0), 99, false), Err(99)), "an 11th pointer is refused");
        let replaced = slots.begin(3, NodeId::new(40, 0), 40, false).ok().flatten().expect("replaced");
        assert_eq!((replaced.pointer_id, replaced.element), (3, 3));
        assert_eq!(slots.node_of(3), Some(NodeId::new(40, 0)));
        assert_eq!(slots.end(3).map(|s| s.element), Some(40));
        assert_eq!(slots.node_of(3), None);
        assert!(slots.end(3).is_none());
        assert!(!slots.has_claimed());
        assert!(slots.begin(3, NodeId::new(40, 0), 40, true).is_ok());
        assert!(slots.has_claimed(), "one finger is enough");
        slots.end(3);
        assert!(!slots.has_claimed());
        let mut ended = Vec::new();
        slots.retain(|s| s.pointer_id % 2 == 0, |s| ended.push(s.pointer_id));
        ended.sort_unstable();
        assert_eq!(ended, [1, 5, 7, 9]);
        let live = |s: &CaptureSlots<u8>| (0..10).filter(|&id| s.get(id).is_some()).count();
        assert_eq!(live(&slots), 5);
        slots.retain(|_| false, |_| {});
        assert_eq!(live(&slots), 0);
    }

    #[test]
    fn owner_rect_is_measured_once_per_epoch() {
        let mut slots = CaptureSlots::<u8>::default();
        let _ = slots.begin(1, NodeId::new(2, 0), 0, false);
        let measures = Cell::new(0);
        let measure = |_: &u8| {
            measures.set(measures.get() + 1);
            rect(measures.get() as f32)
        };
        let slot = slots.get(1).expect("slot");
        assert_eq!(slots.owner_rect(slot, measure).x, 1.0);
        assert_eq!(slots.owner_rect(slot, measure).x, 1.0);
        let epoch = slots.rect_epoch();
        epoch.set(epoch.get().wrapping_add(1));
        assert_eq!(slots.owner_rect(slot, measure).x, 2.0, "scroll / resize re-measures");
        assert_eq!(measures.get(), 2);
    }
}
