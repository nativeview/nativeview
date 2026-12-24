//! Scroll requests that wait for their content to grow (`Scroll::requested_scroll_held_seq`).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_store::NodeId;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use super::scroll_dom::read_scroll_xy_f64;
use crate::events::ProgrammaticScrollGuard;

struct HeldScroll {
    node: NodeId,
    el: web_sys::Element,
    target: (f64, f64),
    /// Offset given so far; any other one means that the user scrolled.
    reached: (f64, f64),
}

impl HeldScroll {
    /// Moves on towards the target. `false` once it is reached or the user took over.
    fn follow(&mut self, guard: &RefCell<ProgrammaticScrollGuard>) -> bool {
        let now = read_scroll_xy_f64(&self.el);
        let taken_over = |now: f64, reached: f64, max: i32| {
            // Content that shrank pulls the offset back to its end by itself.
            let clamped = now < reached && now >= f64::from(max) - 1.0;
            (now - reached).abs() > 1.0 && !clamped
        };
        if !self.el.is_connected()
            || taken_over(now.0, self.reached.0, self.el.scroll_width() - self.el.client_width())
            || taken_over(now.1, self.reached.1, self.el.scroll_height() - self.el.client_height())
        {
            return false;
        }
        self.el.scroll_to_with_x_and_y(self.target.0, self.target.1);
        self.reached = read_scroll_xy_f64(&self.el);
        if self.reached != now {
            guard.borrow_mut().record(self.node, self.reached.0, self.reached.1);
        }
        (self.reached.0 - self.target.0).abs() > 1.0 || (self.reached.1 - self.target.1).abs() > 1.0
    }
}

struct GrowthObserver {
    observer: web_sys::ResizeObserver,
    _callback: Closure<dyn FnMut()>,
}

impl Drop for GrowthObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// The held requests of one surface. Watches their content only while there are any.
#[derive(Default)]
pub(crate) struct HeldScrolls {
    held: Rc<RefCell<Vec<HeldScroll>>>,
    growth: Option<GrowthObserver>,
}

impl HeldScrolls {
    /// Keeps the request `target` of `node`, which its content allowed only up to where `el` is.
    pub(crate) fn hold(
        &mut self,
        node: NodeId,
        el: &web_sys::Element,
        target: (f64, f64),
        guard: &Rc<RefCell<ProgrammaticScrollGuard>>,
    ) {
        self.release(node);
        let reached = read_scroll_xy_f64(el);
        if (reached.0 - target.0).abs() <= 1.0 && (reached.1 - target.1).abs() <= 1.0 {
            return;
        }
        self.held.borrow_mut().push(HeldScroll { node, el: el.clone(), target, reached });
        self.follow_commit(guard);
    }

    pub(crate) fn release(&mut self, node: NodeId) {
        self.held.borrow_mut().retain(|h| h.node != node);
    }

    pub(crate) fn clear(&mut self) {
        self.held.borrow_mut().clear();
        self.growth = None;
    }

    /// Runs after every commit: new content is followed at once, content that grows by itself
    /// later (an image, a font) is watched.
    pub(crate) fn follow_commit(&mut self, guard: &Rc<RefCell<ProgrammaticScrollGuard>>) {
        if self.held.borrow().is_empty() {
            self.growth = None;
            return;
        }
        self.held.borrow_mut().retain_mut(|h| h.follow(guard));
        let growth = match &mut self.growth {
            Some(growth) => growth,
            slot => {
                let held = Rc::clone(&self.held);
                let guard = Rc::clone(guard);
                let callback = Closure::<dyn FnMut()>::new(move || {
                    held.borrow_mut().retain_mut(|h| h.follow(&guard));
                });
                let Ok(observer) = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref())
                else {
                    return;
                };
                slot.insert(GrowthObserver { observer, _callback: callback })
            }
        };
        for held in self.held.borrow().iter() {
            let children = held.el.children();
            for child in (0..children.length()).filter_map(|i| children.item(i)) {
                growth.observer.observe(&child);
            }
        }
    }
}
