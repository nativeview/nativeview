//! How far containers were scrolled that leave the document: a browser forgets it when their element is taken out, also when it
//! is put in elsewhere in the same commit.

use nativeview_abi::hash::HashMap;
use nativeview_abi::ScrollEvent;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Overflow, Scroll, Visual};
use wasm_bindgen::JsCast;

use super::dom::check_visibility;
use super::scroll_dom::read_scroll_xy_f64;
use crate::WebBackend;

struct Kept {
    node: NodeId,
    at: (f64, f64),
}

/// The places of containers whose nodes live on. They wait until the container is in the document again.
#[derive(Default)]
pub(crate) struct KeptScrolls {
    kept: Vec<Kept>,
    stack: Vec<NodeId>,
}

fn can_scroll(store: &NodeStore, node: NodeId, el: &web_sys::Element) -> bool {
    store.has::<Scroll>(node)
        || store.try_row::<Visual>(node).is_some_and(|visual| {
            [visual.overflow_x(), visual.overflow_y()].iter().any(|overflow| matches!(overflow, Overflow::Auto | Overflow::Scroll))
        })
        || el.has_type::<web_sys::HtmlTextAreaElement>()
        || el.has_type::<web_sys::HtmlInputElement>()
}

impl KeptScrolls {
    /// Before the elements of `moved` are touched.
    pub(crate) fn keep(&mut self, store: &NodeStore, moved: &[NodeId], live: &HashMap<NodeId, web_sys::Element>) {
        self.stack.extend(moved.iter().filter(|&&node| store.is_live(node)));
        while let Some(node) = self.stack.pop() {
            self.stack.extend_from_slice(store.children(node));
            if let Some(el) = live.get(&node).filter(|el| el.is_connected())
                && can_scroll(store, node, el)
                && !self.kept.iter().any(|kept| kept.node == node)
            {
                let at = read_scroll_xy_f64(el);
                if at != (0.0, 0.0) {
                    self.kept.push(Kept { node, at });
                }
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.kept.clear();
    }
}

impl WebBackend {
    /// Scrolls containers back to where they were before this commit, once the elements are in their places and have their
    /// styles. Whether any of them had moved.
    pub(crate) fn restore_scrolls(&mut self, store: &NodeStore) -> bool {
        let mut maintain = self.maintain_scroll.take();
        let mut kept = std::mem::take(&mut self.held_scrolls.kept);
        let mut is_moved = false;
        kept.kept.retain(|Kept { node, at }| {
            if !store.is_live(*node) {
                return false;
            }
            let Some(el) = self.live_elements.get(node) else {
                return true;
            };
            // The browser does not scroll what is not shown.
            let is_back = el.is_connected() && check_visibility(el) != Some(false);
            is_moved |= is_back && self.scroll_back(*node, el, *at);
            !is_back
        });
        if let Some(maintain) = maintain.as_deref_mut() {
            let seqs = &self.last_requested_scroll_seq;
            is_moved |= maintain.restore_anchors(store, &self.live_elements, seqs, &mut |node, el, x, y| self.scroll_back(node, el, (x, y)));
        }
        self.held_scrolls.kept = kept;
        self.maintain_scroll = maintain;
        is_moved
    }

    /// Scrolls `el` in a way that is not reported as somebody's scroll. Whether it has moved.
    fn scroll_back(&self, node: NodeId, el: &web_sys::Element, to: (f64, f64)) -> bool {
        let is_at = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() <= 1e-4 && (a.1 - b.1).abs() <= 1e-4;
        let before = read_scroll_xy_f64(el);
        if is_at(before, to) {
            return false;
        }
        el.scroll_to_with_x_and_y(to.0, to.1);
        let after = read_scroll_xy_f64(el);
        if is_at(before, after) {
            return false;
        }
        let state = self.event_state.borrow();
        for (event, guard) in [(ScrollEvent::Scroll, &self.programmatic_scroll_guard), (ScrollEvent::Snap, &self.programmatic_snap_guard)] {
            if state.listens::<Scroll>(node, event) {
                guard.borrow_mut().record(node, after.0, after.1);
            }
        }
        true
    }
}
