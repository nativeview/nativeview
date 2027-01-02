//! Scroll requests that wait for their content to grow (`Scroll::requested_scroll_held_seq`), and where the app was told that
//! its containers are.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::{ScrollEvent, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::Scroll;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use super::scroll_dom::read_scroll_xy_f64;
use crate::events::{EventSinks, ProgrammaticScrollGuard, WebEventState};

pub(crate) struct HeldScroll {
    node: NodeId,
    el: web_sys::Element,
    target: (f64, f64),
    /// Offset given so far; any other one means that the user scrolled.
    reached: (f64, f64),
}

impl HeldScroll {
    /// Whether people have scrolled away from where it got to.
    fn is_taken_over(&self) -> bool {
        let is_moved = |now: f64, reached: f64, max: i32| {
            // Content that shrank pulls the offset back to its end by itself. From right to left, that is below 0.
            let is_at_end = now.abs() < reached.abs() && now.abs() >= f64::from(max) - 1.0;
            (now - reached).abs() > 1.0 && !is_at_end
        };
        let (now, el) = (read_scroll_xy_f64(&self.el), &self.el);
        is_moved(now.0, self.reached.0, el.scroll_width() - el.client_width())
            || is_moved(now.1, self.reached.1, el.scroll_height() - el.client_height())
    }

    /// Moves on towards the target. `false` once it is reached or the user took over.
    /// Always queues events without invoking the host callback so callers drop `held.borrow_mut()`
    /// before notifying a potentially re-entrant `on_event` handler.
    fn follow(
        &mut self,
        guard: &RefCell<ProgrammaticScrollGuard>,
        sinks: &EventSinks,
        emitted: &mut bool,
    ) -> bool {
        let now = read_scroll_xy_f64(&self.el);
        if !self.el.is_connected() || self.is_taken_over() {
            return false;
        }
        self.el.scroll_to_with_x_and_y(self.target.0, self.target.1);
        self.reached = read_scroll_xy_f64(&self.el);
        let is_held = (self.reached.0 - self.target.0).abs() > 1.0 || (self.reached.1 - self.target.1).abs() > 1.0;
        if (self.reached.0 - now.0).abs() > 1e-4 || (self.reached.1 - now.1).abs() > 1e-4 {
            guard.borrow_mut().record(self.node, self.reached.0, self.reached.1);
            if sinks.state.borrow().listens::<Scroll>(self.node, ScrollEvent::Scroll) {
                sinks.queue_scroll_held(self.node, ScrollMetrics::of(&self.el), is_held);
                *emitted = true;
            }
        }
        is_held
    }
}

/// Where a container is, and how much is in it.
#[derive(Clone, Copy)]
pub(crate) struct ScrollMetrics {
    x: f32,
    y: f32,
    content_width: f32,
    content_height: f32,
}

impl ScrollMetrics {
    pub(crate) fn of(el: &web_sys::Element) -> Self {
        Self::at(el, read_scroll_xy_f64(el))
    }

    /// `el` is at `(x, y)`.
    pub(crate) fn at(el: &web_sys::Element, (x, y): (f64, f64)) -> Self {
        let (width, height) = (el.scroll_width(), el.scroll_height());
        Self { x: x as f32, y: y as f32, content_width: width as f32, content_height: height as f32 }
    }

    /// Whether the container is shown. If it is not, everything about it reads as 0, but it has kept its place.
    pub(crate) fn is_shown(self) -> bool {
        let Self { x, y, content_width, content_height } = self;
        [x, y, content_width, content_height].iter().any(|&n| n != 0.0)
    }

    /// Whether the offset is another one than `(x, y)`.
    fn is_elsewhere(self, (x, y): (f32, f32)) -> bool {
        (self.x - x).abs() > 1e-3 || (self.y - y).abs() > 1e-3
    }

    pub(crate) fn event(self, surface: SurfaceId, node: NodeId, timestamp: TimestampUs) -> ScrollEventInput {
        let Self { x, y, content_width, content_height } = self;
        ScrollEventInput { surface, node, timestamp, x, y, content_width, content_height }
    }
}

/// Where `on_scroll` says that containers are. The app gets its events in a batch, and what it asks for while it handles them
/// is carried out after the last one. So any of them can tell of a place that the container has left by then.
#[derive(Default)]
struct ToldScrolls {
    /// Events that the app gets next. `true` for one that answers a request.
    queued: Vec<(NodeId, (f32, f32), bool)>,
    /// What the app got last. A batch of answers only is not in it, so they lead to no other answer.
    heard: Vec<(NodeId, (f32, f32))>,
}

impl ToldScrolls {
    fn queue(&mut self, node: NodeId, metrics: ScrollMetrics, is_answer: bool) {
        self.queued.retain(|told| told.0 != node);
        self.queued.push((node, (metrics.x, metrics.y), is_answer));
    }

    /// The last place of `node` that the app hears of, or has just heard of.
    fn last(&self, node: NodeId) -> Option<(f32, f32)> {
        let queued = self.queued.iter().find(|told| told.0 == node).map(|told| told.1);
        queued.or_else(|| self.heard.iter().find(|told| told.0 == node).map(|told| told.1))
    }

    fn deliver(&mut self, events: usize) {
        let has_others = events > self.queued.iter().filter(|told| told.2).count();
        self.heard.clear();
        self.heard.extend(self.queued.drain(..).filter(|told| has_others || !told.2).map(|(node, at, _)| (node, at)));
    }
}

/// What the events and the commits of a surface both know about its containers.
#[derive(Default)]
pub(crate) struct SharedScrolls {
    held: RefCell<Vec<HeldScroll>>,
    told: RefCell<ToldScrolls>,
}

impl SharedScrolls {
    /// The app gets what is queued for it, in a batch of so many `events`.
    pub(crate) fn deliver(&self, events: usize) {
        self.told.borrow_mut().deliver(events);
    }
}

impl EventSinks {
    /// The browser says that `node` was scrolled. If people did that, it waits for nothing any more.
    pub(crate) fn let_go_if_taken_over(&self, node: NodeId) {
        if let Ok(mut held) = self.held_scrolls.held.try_borrow_mut() {
            held.retain(|h| h.node != node || !h.is_taken_over());
        }
    }

    /// Queues where `node` is, for the next host dispatch to deliver. What is hidden has nothing new to say.
    pub(crate) fn queue_scroll(&self, node: NodeId, metrics: ScrollMetrics) {
        if metrics.is_shown() {
            self.queue_first_scroll(node, metrics);
        }
    }

    /// Queues where `node` is for somebody who has not heard of it yet.
    fn queue_first_scroll(&self, node: NodeId, metrics: ScrollMetrics) {
        let is_held = self.held_scrolls.held.borrow().iter().any(|h| h.node == node);
        self.queue_scroll_held(node, metrics, is_held);
    }

    /// Notes that an event is queued that says where `node` is.
    pub(crate) fn note_scroll(&self, node: NodeId, metrics: ScrollMetrics) {
        self.held_scrolls.told.borrow_mut().queue(node, metrics, false);
    }

    /// The app asked for a place, and `el` is there. It knows that, unless the last event about `node` says something else.
    pub(crate) fn correct_scroll(&self, node: NodeId, el: &web_sys::Element) {
        let Some(last) = self.held_scrolls.told.borrow().last(node) else { return };
        let metrics = ScrollMetrics::of(el);
        if metrics.is_elsewhere(last) && self.state.borrow().listens::<Scroll>(node, ScrollEvent::Scroll) {
            self.queue_scroll(node, metrics);
            self.held_scrolls.told.borrow_mut().queue(node, metrics, true);
        }
    }

    fn queue_scroll_held(&self, node: NodeId, metrics: ScrollMetrics, is_held: bool) {
        self.note_scroll(node, metrics);
        self.queue(|q, surface, timestamp| q.push_scroll_held(metrics.event(surface, node, timestamp), is_held));
    }
}

struct GrowthObserver {
    observer: web_sys::ResizeObserver,
    _callback: Closure<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>,
}

impl Drop for GrowthObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// The held requests and initial-scroll-seed tracking of one surface.
#[derive(Default)]
pub(crate) struct HeldScrolls {
    pub(crate) kept: super::kept_scroll::KeptScrolls,
    pub(crate) shared: Rc<SharedScrolls>,
    growth: Option<GrowthObserver>,
    seeded_gen: Vec<u32>,
}

impl HeldScrolls {
    /// Keeps the request `target` of `node`, which its content allowed only up to where `el` is.
    pub(crate) fn hold(
        &mut self,
        node: NodeId,
        el: &web_sys::Element,
        target: (f64, f64),
        guard: &Rc<RefCell<ProgrammaticScrollGuard>>,
        sinks: &EventSinks,
    ) {
        self.release(node);
        let reached = read_scroll_xy_f64(el);
        if (reached.0 - target.0).abs() <= 1.0 && (reached.1 - target.1).abs() <= 1.0 {
            return;
        }
        self.shared.held.borrow_mut().push(HeldScroll { node, el: el.clone(), target, reached });
        self.follow_commit(guard, sinks);
    }

    /// Marks `id` seeded for its current generation and queues one committed `ScrollEvent::Scroll`
    /// snapshot when `state` listens to it (deduping with [`Self::seed_newly_subscribed`] in the
    /// same commit).
    pub(crate) fn queue_committed_scroll(
        &mut self,
        id: NodeId,
        el: &web_sys::Element,
        state: &WebEventState,
        sinks: &EventSinks,
    ) {
        if !state.listens::<Scroll>(id, ScrollEvent::Scroll) {
            return;
        }
        let idx = id.index();
        if self.seeded_gen.len() <= idx {
            self.seeded_gen.resize(idx + 1, 0);
        }
        self.seeded_gen[idx] = u32::from(id.generation()) + 1;
        sinks.queue_scroll(id, ScrollMetrics::of(el));
    }

    pub(crate) fn release(&mut self, node: NodeId) {
        self.shared.held.borrow_mut().retain(|h| h.node != node);
    }

    pub(crate) fn clear(&mut self) {
        self.kept.clear();
        self.shared.held.borrow_mut().clear();
        *self.shared.told.borrow_mut() = ToldScrolls::default();
        self.growth = None;
        self.seeded_gen.clear();
    }

    /// Queues one initial `ScrollEvent::Scroll` snapshot for any connected element that newly
    /// gained a `ScrollEvent::Scroll` listener in `changes`, independent of `layout_events_used()`.
    pub(crate) fn seed_newly_subscribed(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        state: &WebEventState,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        sinks: &EventSinks,
    ) {
        for &id in &changes.removed {
            if let Some(slot) = self.seeded_gen.get_mut(id.index()) {
                *slot = 0;
            }
        }
        let Some(tc) = changes.table(Scroll::slot()) else { return; };
        for &id in &tc.detached {
            if let Some(slot) = self.seeded_gen.get_mut(id.index()) {
                *slot = 0;
            }
        }
        for &id in &tc.nodes {
            if !store.is_live(id) { continue; }
            let idx = id.index();
            if !state.listens::<Scroll>(id, ScrollEvent::Scroll) {
                if let Some(slot) = self.seeded_gen.get_mut(idx) {
                    *slot = 0;
                }
                continue;
            }
            let gen_tag = u32::from(id.generation()) + 1;
            if self.seeded_gen.get(idx).copied().unwrap_or(0) == gen_tag {
                continue;
            }
            let Some(el) = live_elements.get(&id).filter(|el| el.is_connected()) else {
                continue;
            };
            if self.seeded_gen.len() <= idx {
                self.seeded_gen.resize(idx + 1, 0);
            }
            self.seeded_gen[idx] = gen_tag;
            sinks.queue_first_scroll(id, ScrollMetrics::of(el));
        }
    }

    /// Runs after every commit: new content is followed at once, content that grows by itself
    /// later (an image, a font) is watched.
    pub(crate) fn follow_commit(
        &mut self,
        guard: &Rc<RefCell<ProgrammaticScrollGuard>>,
        sinks: &EventSinks,
    ) {
        if self.shared.held.borrow().is_empty() {
            self.growth = None;
            return;
        }
        let mut queued = false;
        self.shared.held.borrow_mut().retain_mut(|h| h.follow(guard, sinks, &mut queued));
        let growth = match &mut self.growth {
            Some(growth) => growth,
            slot => {
                let shared = Rc::clone(&self.shared);
                let guard = Rc::clone(guard);
                let sinks = sinks.clone();
                let callback = Closure::<dyn FnMut(_, _)>::new(move |_: js_sys::Array, observer: web_sys::ResizeObserver| {
                    let mut any_queued = false;
                    {
                        let Ok(mut list) = shared.held.try_borrow_mut() else { return; };
                        list.retain_mut(|h| h.follow(&guard, &sinks, &mut any_queued));
                        if list.is_empty() {
                            observer.disconnect();
                        }
                    }
                    if any_queued {
                        sinks.emit(|_, _, _| {});
                    }
                });
                let Ok(observer) = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref())
                else {
                    return;
                };
                slot.insert(GrowthObserver { observer, _callback: callback })
            }
        };
        for held in self.shared.held.borrow().iter() {
            let children = held.el.children();
            for child in (0..children.length()).filter_map(|i| children.item(i)) {
                growth.observer.observe(&child);
            }
        }
    }
}
