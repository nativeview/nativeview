//! Plays the plans of [`super`] on live elements.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, Function, Object, Reflect};
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::table_system::reduce_animations::{ReduceAnimationsWatch, prefers_reduce_animations};
use nativeview_motion::{Motion, MotionPreference, ScrollAnimations, ScrollAnimationsView};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::transform::Transform2D;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use super::register::Register;
use super::{Frame, NamedPart, NamedPlan, frame_at, plan};
use crate::waapi_dom::{element_animate, element_hold, set};

thread_local! {
    static SURFACES: RefCell<HashMap<u64, Surface>> = RefCell::default();
}

#[derive(Default)]
struct Surface {
    register: Register,
    followers: HashMap<NodeId, Follower>,
    /// Plays everything anew when the reader turns reduced motion on or off.
    watch: Option<ReduceAnimationsWatch>,
    /// Total number of `plan()` builds on this surface (guarded by tests).
    plan_builds: u64,
}

/// A node with everything that its animations come from.
struct Follower {
    words: Vec<u32>,
    authored: Transform2D,
    element: Element,
    container_node: NodeId,
    container: Element,
    playing: Option<(NamedPlan, Playing)>,
}

enum Playing {
    Timelines(Vec<Animation>),
    /// For a browser without scroll timelines: a listener holds the values of each offset.
    Listener(Element, Closure<dyn FnMut()>, Rc<RefCell<Option<Animation>>>),
}

impl Drop for Playing {
    fn drop(&mut self) {
        match self {
            Self::Timelines(animations) => animations.iter().for_each(Animation::cancel),
            Self::Listener(container, listener, held) => {
                let _ = container.remove_event_listener_with_callback("scroll", listener.as_ref().unchecked_ref());
                if let Some(animation) = held.borrow_mut().take() {
                    animation.cancel();
                }
            }
        }
    }
}

impl Follower {
    fn play(&mut self, pref: MotionPreference, plan_builds: &mut u64) {
        *plan_builds += 1;
        let next = ScrollAnimationsView::from_words(&self.words).and_then(|specs| plan(specs, self.authored, pref));
        let Some(next) = next else {
            self.playing = None;
            return;
        };
        if self.playing.as_ref().is_some_and(|(plan, _)| *plan == next) {
            return;
        }
        let playing = play_timelines(&next, &self.element, &self.container).or_else(|| self.play_listener(pref));
        // The new one plays before the old one ends, so that no frame has neither.
        self.playing = playing.map(|playing| (next, playing));
    }

    fn refresh_listener(&self) {
        if let Some((_, Playing::Listener(_, listener, _))) = &self.playing {
            let callback = listener.as_ref().unchecked_ref::<Function>();
            let _ = callback.call0(&JsValue::NULL);
        }
    }

    fn play_listener(&self, pref: MotionPreference) -> Option<Playing> {
        let held = Rc::new(RefCell::new(None::<Animation>));
        let (words, authored) = (self.words.clone(), self.authored);
        let (target, source, shown) = (self.element.clone(), self.container.clone(), Rc::clone(&held));
        let listener = Closure::<dyn FnMut()>::new(move || {
            let Some(specs) = ScrollAnimationsView::from_words(&words) else { return };
            let offset = [source.scroll_left().abs() as f32, source.scroll_top() as f32];
            let next = element_hold(&target, &keyframe(&frame_at(specs, authored, offset, pref)));
            if let Some(before) = std::mem::replace(&mut *shown.borrow_mut(), next) {
                before.cancel();
            }
        });
        let callback = listener.as_ref().unchecked_ref::<Function>();
        self.container.add_event_listener_with_callback("scroll", callback).ok()?;
        let _ = callback.call0(&JsValue::NULL);
        Some(Playing::Listener(self.container.clone(), listener, held))
    }
}

/// Notes what the `nv.motion` row of `node` says about named containers.
pub(crate) fn commit_node(surface: u64, store: &NodeStore, node: NodeId) {
    SURFACES.with_borrow_mut(|surfaces| {
        if !surfaces.contains_key(&surface) && !super::is_named(store, node) {
            return;
        }
        let Surface { register, followers, .. } = surfaces.entry(surface).or_default();
        register.commit_node(store, node);
        if !register.is_following(node) {
            followers.remove(&node);
        }
    });
}

pub(crate) fn commit(surface: u64, changes: &ChangeSet) {
    SURFACES.with_borrow_mut(|surfaces| {
        if let Some(surface) = surfaces.get_mut(&surface) {
            surface.register.commit(changes);
        }
    });
}

pub(crate) fn retagged(surface: u64, node: NodeId) {
    SURFACES.with_borrow_mut(|surfaces| {
        if let Some(surface) = surfaces.get_mut(&surface) {
            surface.register.retagged(node);
        }
    });
}

pub(crate) fn remove_node(surface: u64, node: NodeId) {
    SURFACES.with_borrow_mut(|surfaces| {
        if let Some(Surface { register, followers, .. }) = surfaces.get_mut(&surface) {
            register.remove_node(node);
            followers.remove(&node);
        }
    });
}

pub(crate) fn reset(surface: u64) {
    SURFACES.with_borrow_mut(|surfaces| surfaces.remove(&surface));
}

pub(crate) fn plan_builds(surface: u64) -> u64 {
    SURFACES.with_borrow(|surfaces| surfaces.get(&surface).map_or(0, |s| s.plan_builds))
}

/// Plays what has changed, once all elements are in their places.
pub(crate) fn after_live_commit(surface: u64, store: &NodeStore, live: &HashMap<NodeId, Element>) {
    SURFACES.with_borrow_mut(|surfaces| {
        let Some(Surface { register, followers, watch, plan_builds }) = surfaces.get_mut(&surface) else { return };
        let layout_changed = register.take_layout_changed_containers();
        if !layout_changed.is_empty() {
            for follower in followers.values() {
                if layout_changed.contains(&follower.container_node) {
                    follower.refresh_listener();
                }
            }
        }
        if !register.has_dirty() {
            return;
        }
        let stale = register.take_dirty();
        if watch.is_none() {
            *watch = ReduceAnimationsWatch::new(move || preference_changed(surface));
        }
        let pref = MotionPreference::from_reduced_motion(prefers_reduce_animations());
        for node in stale {
            let row = store.try_row::<Motion>(node);
            let specs = row.and_then(|row| store.resource::<ScrollAnimations>(row.scroll_animations()));
            let Some((specs, name)) = specs.and_then(|specs| Some((specs, super::name(specs)?))) else { continue };
            let Some(container_node) = register.container(name) else {
                // A commit that gives the name to a container looks at this node again.
                followers.remove(&node);
                continue;
            };
            let (Some(element), Some(container)) = (live.get(&node), live.get(&container_node)) else {
                followers.remove(&node);
                register.mark_pending(node);
                continue;
            };
            let mut next = Follower {
                words: specs.words().to_vec(),
                authored: crate::authored_transform(store, node).unwrap_or(Transform2D::IDENTITY),
                element: element.clone(),
                container_node,
                container: container.clone(),
                playing: None,
            };
            let before = followers.remove(&node);
            let (same, other) = match before {
                Some(before) if before.element == next.element && before.container == next.container => (before.playing, None),
                before => (None, before),
            };
            next.playing = same;
            next.play(pref, plan_builds);
            drop(other);
            followers.insert(node, next);
        }
    });
}

fn preference_changed(surface: u64) {
    let pref = MotionPreference::from_reduced_motion(prefers_reduce_animations());
    SURFACES.with_borrow_mut(|surfaces| {
        if let Some(Surface { followers, plan_builds, .. }) = surfaces.get_mut(&surface) {
            followers.values_mut().for_each(|follower| follower.play(pref, plan_builds));
        }
    });
}

fn keyframe(frame: &Frame) -> Object {
    let object = Object::new();
    for (name, value) in frame {
        // Keyframes name properties as JavaScript does, and custom ones as CSS does.
        let name = if *name == "border-radius" { "borderRadius" } else { name };
        set(&object, name, &JsValue::from_str(value));
    }
    object
}

/// `None` in a browser without `ScrollTimeline`.
fn play_timelines(plan: &NamedPlan, element: &Element, container: &Element) -> Option<Playing> {
    let constructor: Function = Reflect::get(&js_sys::global(), &JsValue::from_str("ScrollTimeline")).ok()?.dyn_into().ok()?;
    let animations = plan.parts.iter().map(|part| play_part(part, &constructor, element, container));
    Some(Playing::Timelines(animations.collect::<Option<_>>()?))
}

fn play_part(part: &NamedPart, constructor: &Function, element: &Element, container: &Element) -> Option<Animation> {
    let source = Object::new();
    set(&source, "source", container.as_ref());
    // Logical `inline` / `block` matches `ScrollTimelineSource::Named::progress` in both LTR and RTL.
    set(&source, "axis", &JsValue::from_str(if part.horizontal { "inline" } else { "block" }));
    let timeline = Reflect::construct(constructor, &Array::of1(&source)).ok()?;
    let frames: Array = part.frames.iter().map(|(offset, frame)| {
        let object = keyframe(frame);
        set(&object, "offset", &JsValue::from_f64(f64::from(*offset)));
        object
    }).collect();
    let options = Object::new();
    set(&options, "timeline", &timeline);
    set(&options, "fill", &JsValue::from_str("both"));
    for (key, offset) in [("rangeStart", part.range.0), ("rangeEnd", part.range.1)] {
        set(&options, key, &JsValue::from_str(&format!("{offset}px")));
    }
    element_animate(element, &frames, &options)
}
