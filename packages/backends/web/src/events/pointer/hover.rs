//! `pointerover` / `pointerout` -> non-bubbling W3C `PointerLeave` (bottom-up) and
//! `PointerEnter` (top-down) per `pointerId` ([`HoverChains`]: a mouse, a pen and every touch
//! contact each keep their own entered chain, so they never leave / enter for each other).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventFlags, InteractionEvent, NodeId};
use nativeview_tables::tables::Interaction;
use wasm_bindgen::JsCast;

use super::{on_root, owned_chain, ChainScratch, Sample};
use crate::events::{owned_target, target_to_element, DomListenerGuard};
use crate::events_dom::EventSinks;

/// The entered `data-nv-id` chain of every pointer over the root, keyed by `pointerId`. Chains of
/// pointers that left stay allocated past `live` for reuse (no per-event `Vec`).
#[derive(Debug, Default)]
pub(crate) struct HoverChains {
    chains: Vec<(i32, Vec<NodeId>)>,
    live: usize,
    /// Reused `(leaves, enters)` buffers of [`enter_chain`].
    scratch: (Vec<NodeId>, Vec<NodeId>),
}

pub(crate) type SharedHover = Rc<RefCell<HoverChains>>;

impl HoverChains {
    /// The slot of `pointer_id`'s entered chain (an empty one when it was not over the root).
    fn index_of(&mut self, pointer_id: i32) -> usize {
        match self.chains[..self.live].iter().position(|(p, _)| *p == pointer_id) {
            Some(i) => i,
            None => {
                if self.live == self.chains.len() {
                    self.chains.push((pointer_id, Vec::new()));
                }
                let entry = &mut self.chains[self.live];
                entry.0 = pointer_id;
                entry.1.clear();
                self.live += 1;
                self.live - 1
            }
        }
    }

    /// `pointer_id`'s entered chain and the transition buffers.
    fn transition_mut(&mut self, pointer_id: i32) -> (&mut Vec<NodeId>, &mut Vec<NodeId>, &mut Vec<NodeId>) {
        let i = self.index_of(pointer_id);
        let (leaves, enters) = &mut self.scratch;
        (&mut self.chains[i].1, leaves, enters)
    }

    /// Ends `pointer_id`'s chain (it left the root), handing its nodes to `f` first.
    pub(crate) fn end(&mut self, pointer_id: i32, f: impl FnOnce(&[NodeId])) {
        if let Some(i) = self.chains[..self.live].iter().position(|(p, _)| *p == pointer_id) {
            f(&self.chains[i].1);
            self.live -= 1;
            self.chains.swap(i, self.live);
        }
    }

    /// Ends every chain.
    pub(crate) fn clear(&mut self) {
        self.live = 0;
    }

    /// Drops the nodes `keep` rejects from every chain.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(NodeId) -> bool) {
        for (_, chain) in &mut self.chains[..self.live] {
            chain.retain(|&id| keep(id));
        }
    }
}

/// Attaches `pointerover` + `pointerout` on `root`.
pub(crate) fn attach_pointer_hover(root: &web_sys::Element, sinks: &EventSinks, hover: &SharedHover) -> [DomListenerGuard; 2] {
    [attach_pointerover(root, sinks, hover), attach_pointerout(root, sinks, hover)]
}

fn emit_all(sinks: &EventSinks, s: &Sample, leaves: &[NodeId], enters: &[NodeId]) {
    for &id in leaves {
        s.emit(sinks, id, InteractionEvent::PointerLeave, EventFlags::NO_BUBBLE, None);
    }
    for &id in enters {
        s.emit(sinks, id, InteractionEvent::PointerEnter, EventFlags::NO_BUBBLE, None);
    }
}

fn attach_pointerover(root: &web_sys::Element, sinks: &EventSinks, hover: &SharedHover) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let hover = Rc::clone(hover);
    let scratch = ChainScratch::default();
    let ids = RefCell::new(Vec::new());
    on_root(root, "pointerover", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let _clear = super::ClearChain(&scratch);
        if owned_chain(&ev, &r, &scratch).is_none() {
            return;
        }
        let mut ids = ids.borrow_mut();
        ids.clear();
        ids.extend(scratch.borrow().iter().map(|&(id, _)| id));
        enter_chain(&sinks, &hover, &Sample::new(pe, -1, &r), &ids);
    })
}

#[inline]
fn can_hover_pointer_type(pointer_type: u8) -> bool {
    matches!(
        pointer_type,
        nativeview_abi::NV_POINTER_TYPE_MOUSE | nativeview_abi::NV_POINTER_TYPE_PEN
    )
}

/// The pointer of `s` is over `next` (innermost first): `PointerLeave` to what it left, bottom-up,
/// then `PointerEnter` to what it entered, top-down.
pub(super) fn enter_chain(sinks: &EventSinks, hover: &SharedHover, s: &Sample, next: &[NodeId]) {
    let (leaves, enters) = {
        let mut chains = hover.borrow_mut();
        let (prev, leaves, enters) = chains.transition_mut(s.pointer_id as i32);
        let st = sinks.state.borrow();
        leaves.clear();
        leaves.extend(prev.iter().copied().filter(|id| {
            !next.contains(id) && st.listens::<Interaction>(*id, InteractionEvent::PointerLeave)
        }));
        enters.clear();
        enters.extend(next.iter().rev().copied().filter(|id| {
            !prev.contains(id) && st.listens::<Interaction>(*id, InteractionEvent::PointerEnter)
        }));
        prev.clear();
        prev.extend_from_slice(next);
        // Handed out for the emission: it may re-enter through the app.
        (std::mem::take(leaves), std::mem::take(enters))
    };
    // Match CSS `@media (hover: hover)`: only primary mouse/pen pointers drive `:hover` state so
    // touch taps/scrubs never set `:hover` or clobber mouse hover.
    let tracker_changed = s.primary
        && can_hover_pointer_type(s.pointer_type)
        && sinks.interaction.borrow_mut().sync_hover_chain(next);
    let emitted = !leaves.is_empty() || !enters.is_empty();
    emit_all(sinks, s, &leaves, &enters);
    hover.borrow_mut().scratch = (leaves, enters);
    if !emitted && tracker_changed {
        sinks.notify_interaction_refresh();
    }
}

fn attach_pointerout(root: &web_sys::Element, sinks: &EventSinks, hover: &SharedHover) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let hover = Rc::clone(hover);
    let leaves = RefCell::new(Vec::new());
    on_root(root, "pointerout", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        if !target_to_element(ev.target()).is_some_and(|el| owned_target(&el, &r)) {
            return;
        }
        if target_to_element(pe.related_target()).is_some_and(|rel| owned_target(&rel, &r)) {
            return;
        }
        let mut leaves = leaves.borrow_mut();
        leaves.clear();
        {
            let st = sinks.state.borrow();
            hover.borrow_mut().end(pe.pointer_id(), |prev| {
                leaves.extend(prev.iter().copied().filter(|&id| st.listens::<Interaction>(id, InteractionEvent::PointerLeave)));
            });
        }
        let tracker_changed = pe.is_primary()
            && can_hover_pointer_type(super::pointer_type_code(pe))
            && sinks.interaction.borrow_mut().sync_hover_chain(&[]);
        if !leaves.is_empty() {
            emit_all(&sinks, &Sample::new(pe, -1, &r), &leaves, &[]);
        } else if tracker_changed {
            sinks.notify_interaction_refresh();
        }
    })
}
