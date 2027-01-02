//! Plays the plans of [`super`] on live elements.

use std::cell::RefCell;

use js_sys::{Array, Function, Object, Reflect};
use nativeview_abi::hash::HashMap;
use nativeview_abi::Key64;
use nativeview_backend_web::table_system::reduce_animations::prefers_reduce_animations;
use nativeview_motion::{Motion, MotionPreference, ScrollAnimations};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::Transform;
use nativeview_tables::transform::Transform2D;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use super::{NamedPlan, frame_at, plan};
use crate::waapi_dom::{element_animate, element_hold, set};

thread_local! {
    static SURFACES: RefCell<HashMap<u64, Surface>> = RefCell::default();
}

/// The named containers of a surface, and the nodes that follow one.
#[derive(Default)]
struct Surface {
    names: Vec<(Key64, NodeId)>,
    followers: HashMap<NodeId, Option<Following>>,
}

struct Following {
    plan: NamedPlan,
    element: Element,
    container: Element,
    playing: Playing,
}

enum Playing {
    Timeline(Animation),
    /// For a browser without scroll timelines: a listener holds the values of each offset.
    Listener(Closure<dyn FnMut()>, std::rc::Rc<RefCell<Option<Animation>>>),
}

impl Drop for Following {
    fn drop(&mut self) {
        match &self.playing {
            Playing::Timeline(animation) => animation.cancel(),
            Playing::Listener(listener, held) => {
                let _ = self.container.remove_event_listener_with_callback("scroll", listener.as_ref().unchecked_ref());
                if let Some(animation) = held.borrow_mut().take() {
                    animation.cancel();
                }
            }
        }
    }
}

/// Notes what the `nv.motion` row of `node` says about named containers.
pub(crate) fn commit_node(surface: u64, store: &NodeStore, node: NodeId) {
    let row = store.try_row::<Motion>(node);
    let name = row.as_ref().map_or(Key64::default(), |row| Key64(row.scroll_name()));
    let follows = row.as_ref().and_then(|row| store.resource::<ScrollAnimations>(row.scroll_animations()))
        .is_some_and(|specs| super::named_tracks(specs).next().is_some());
    SURFACES.with_borrow_mut(|surfaces| {
        if name == Key64::default() && !follows && !surfaces.contains_key(&surface) {
            return;
        }
        let Surface { names, followers } = surfaces.entry(surface).or_default();
        if names.iter().find(|known| known.1 == node).map_or(Key64::default(), |known| known.0) != name {
            names.retain(|known| known.1 != node);
            if name != Key64::default() {
                names.push((name, node));
            }
        }
        if follows {
            followers.entry(node).or_insert(None);
        } else {
            followers.remove(&node);
        }
    });
}

pub(crate) fn remove_node(surface: u64, node: NodeId) {
    SURFACES.with_borrow_mut(|surfaces| {
        if let Some(Surface { names, followers }) = surfaces.get_mut(&surface) {
            names.retain(|known| known.1 != node);
            followers.remove(&node);
        }
    });
}

pub(crate) fn reset(surface: u64) {
    SURFACES.with_borrow_mut(|surfaces| surfaces.remove(&surface));
}

/// Plays what has changed, once all elements are in their places.
pub(crate) fn after_live_commit(surface: u64, store: &NodeStore, live: &HashMap<NodeId, Element>) {
    SURFACES.with_borrow_mut(|surfaces| {
        let Some(Surface { names, followers }) = surfaces.get_mut(&surface) else { return };
        if followers.is_empty() {
            return;
        }
        let pref = MotionPreference::from_reduced_motion(prefers_reduce_animations());
        for (&node, following) in followers.iter_mut() {
            let next = (|| {
                let row = store.try_row::<Motion>(node)?;
                let specs = store.resource::<ScrollAnimations>(row.scroll_animations())?;
                let authored = store.try_row::<Transform>(node).map_or(Transform2D::IDENTITY, Transform2D::from_ref);
                let plan = plan(specs, authored, pref)?;
                let container = names.iter().rev().find(|known| known.0 == plan.name).and_then(|known| live.get(&known.1))?;
                Some((specs, authored, plan, live.get(&node)?, container))
            })();
            let Some((specs, authored, plan, element, container)) = next else {
                *following = None;
                continue;
            };
            if following.as_ref().is_some_and(|now| now.plan == plan && now.element == *element && now.container == *container) {
                continue;
            }
            // The new one plays before the old one ends, so that no frame has neither.
            let playing = play_timeline(&plan, element, container).map(Playing::Timeline).or_else(|| {
                let words = specs.words().to_vec();
                play_listener(words, authored, pref, plan.horizontal, element, container)
            });
            *following = playing.map(|playing| Following { plan, element: element.clone(), container: container.clone(), playing });
        }
    });
}

fn keyframe(frame: &[(&'static str, String)]) -> Object {
    let object = Object::new();
    for (name, value) in frame {
        set(&object, name, &JsValue::from_str(value));
    }
    object
}

/// `None` in a browser without `ScrollTimeline`.
fn play_timeline(plan: &NamedPlan, element: &Element, container: &Element) -> Option<Animation> {
    let constructor: Function = Reflect::get(&js_sys::global(), &JsValue::from_str("ScrollTimeline")).ok()?.dyn_into().ok()?;
    let source = Object::new();
    set(&source, "source", container.as_ref());
    set(&source, "axis", &JsValue::from_str(if plan.horizontal { "inline" } else { "block" }));
    let timeline = Reflect::construct(&constructor, &Array::of1(&source)).ok()?;
    let frames: Array = plan.frames.iter().map(|(offset, frame)| {
        let object = keyframe(frame);
        set(&object, "offset", &JsValue::from_f64(f64::from(*offset)));
        object
    }).collect();
    let options = Object::new();
    set(&options, "timeline", &timeline);
    set(&options, "fill", &JsValue::from_str("both"));
    for (key, offset) in [("rangeStart", plan.range.0), ("rangeEnd", plan.range.1)] {
        set(&options, key, &JsValue::from_str(&format!("{offset}px")));
    }
    element_animate(element, &frames, &options)
}

fn play_listener(
    words: Vec<u32>, authored: Transform2D, pref: MotionPreference, horizontal: bool, element: &Element, container: &Element,
) -> Option<Playing> {
    let held = std::rc::Rc::new(RefCell::new(None::<Animation>));
    let (target, source, shown) = (element.clone(), container.clone(), std::rc::Rc::clone(&held));
    let listener = Closure::<dyn FnMut()>::new(move || {
        let Some(specs) = nativeview_motion::ScrollAnimationsView::from_words(&words) else { return };
        let offset = if horizontal { source.scroll_left().abs() } else { source.scroll_top() } as f32;
        let next = element_hold(&target, &keyframe(&frame_at(specs, authored, offset, pref)));
        if let Some(before) = std::mem::replace(&mut *shown.borrow_mut(), next) {
            before.cancel();
        }
    });
    let callback = listener.as_ref().unchecked_ref::<Function>();
    container.add_event_listener_with_callback("scroll", callback).ok()?;
    let _ = callback.call0(&JsValue::NULL);
    Some(Playing::Listener(listener, held))
}
