//! `pointerover` / `pointerout` -> non-bubbling W3C `PointerLeave` (bottom-up) and
//! `PointerEnter` (top-down) over a reused `entered_chain`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventFlags, InteractionEvent, NodeId};
use nativeview_tables::tables::Interaction;
use wasm_bindgen::JsCast;

use super::{on_root, owned_chain, ChainScratch, Sample};
use crate::events::{owned_target, target_to_element, DomListenerGuard};
use crate::events_dom::EventSinks;

/// Attaches `pointerover` + `pointerout` on `root`.
pub(crate) fn attach_pointer_hover(
    root: &web_sys::Element,
    sinks: &EventSinks,
    entered_chain: &Rc<RefCell<Vec<NodeId>>>,
) -> [DomListenerGuard; 2] {
    [attach_pointerover(root, sinks, entered_chain), attach_pointerout(root, sinks, entered_chain)]
}

fn emit_all(sinks: &EventSinks, s: &Sample, leaves: &[NodeId], enters: &[NodeId]) {
    for &id in leaves {
        s.emit(sinks, id, InteractionEvent::PointerLeave, EventFlags::NO_BUBBLE, None);
    }
    for &id in enters {
        s.emit(sinks, id, InteractionEvent::PointerEnter, EventFlags::NO_BUBBLE, None);
    }
}

fn attach_pointerover(
    root: &web_sys::Element,
    sinks: &EventSinks,
    entered_chain: &Rc<RefCell<Vec<NodeId>>>,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let entered = Rc::clone(entered_chain);
    let scratch = ChainScratch::default();
    let transitions = RefCell::new((Vec::new(), Vec::new()));
    on_root(root, "pointerover", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        if owned_chain(&ev, &r, &scratch).is_none() {
            return;
        }
        let next = scratch.borrow();
        let mut t = transitions.borrow_mut();
        let (leaves, enters) = &mut *t;
        leaves.clear();
        enters.clear();
        {
            let mut prev = entered.borrow_mut();
            let st = sinks.state.borrow();
            leaves.extend(prev.iter().copied().filter(|&id| {
                !next.iter().any(|&(nid, _)| nid == id) && st.listens::<Interaction>(id, InteractionEvent::PointerLeave)
            }));
            enters.extend(next.iter().rev().map(|&(id, _)| id).filter(|id| {
                !prev.contains(id) && st.listens::<Interaction>(*id, InteractionEvent::PointerEnter)
            }));
            prev.clear();
            prev.extend(next.iter().map(|&(id, _)| id));
        }
        if !leaves.is_empty() || !enters.is_empty() {
            emit_all(&sinks, &Sample::new(pe, -1), leaves, enters);
        }
    })
}

fn attach_pointerout(
    root: &web_sys::Element,
    sinks: &EventSinks,
    entered_chain: &Rc<RefCell<Vec<NodeId>>>,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let entered = Rc::clone(entered_chain);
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
            let mut prev = entered.borrow_mut();
            let st = sinks.state.borrow();
            leaves.extend(prev.iter().copied().filter(|&id| st.listens::<Interaction>(id, InteractionEvent::PointerLeave)));
            prev.clear();
        }
        if !leaves.is_empty() {
            emit_all(&sinks, &Sample::new(pe, -1), &leaves, &[]);
        }
    })
}
