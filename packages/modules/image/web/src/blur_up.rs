//! The live blur-up of an image: the placeholder is blurred until the picture has arrived, then the
//! blur goes away.
//!
//! Both effects are Web Animations on top of the styles of the node: the blur is added to the
//! filter the node has, and the placeholder below the picture is hidden. Nothing is written into the
//! `style` of the node, so nothing of it has to be read, kept or put back.

use std::cell::RefCell;

use nativeview_image::{ImageRevealPhase, ImageRevealState};
use nativeview_store::{NodeId, ResourceId};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element, Event, HtmlImageElement};

/// What an image shows: its source, the hash of the content, and the hash of its candidates.
pub(crate) type SourceSignature = (ResourceId, u64, u64);

const REVEAL_MS: f64 = 220.0;
const IMAGE_EVENTS: [&str; 2] = ["load", "error"];

struct Reveal {
    system: u64,
    node: NodeId,
    el: HtmlImageElement,
    source: SourceSignature,
    state: ImageRevealState,
    /// The emulation of `object-view-box` paints the picture itself as the background.
    emulation_owns_bg: bool,
    blur: Option<Animation>,
    uncovered: Option<Animation>,
    on_event: Option<Closure<dyn FnMut(Event)>>,
}

thread_local! {
    static REVEALS: RefCell<Vec<Reveal>> = const { RefCell::new(Vec::new()) };
}

// web-sys keeps its own `Element.animate` behind `web_sys_unstable_apis`.
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(extends = Element)]
    type Animatable;

    #[wasm_bindgen(method, catch)]
    fn animate(
        this: &Animatable,
        keyframes: &js_sys::Object,
        options: &js_sys::Object,
    ) -> Result<Animation, JsValue>;
}

fn object<const N: usize>(entries: [(&str, JsValue); N]) -> js_sys::Object {
    let object = js_sys::Object::new();
    for (key, value) in entries {
        let _ = js_sys::Reflect::set(&object, &key.into(), &value);
    }
    object
}

/// The blur, added to the filter of the node. It stands still until it is played.
fn start_blur(el: &Element) -> Option<Animation> {
    let blur = el
        .unchecked_ref::<Animatable>()
        .animate(
            &object([("filter", js_sys::Array::of2(&"blur(12px)".into(), &"blur(0px)".into()).into())]),
            &object([
                ("duration", REVEAL_MS.into()),
                ("easing", "ease-out".into()),
                ("composite", "add".into()),
            ]),
        )
        .ok()?;
    let _ = blur.pause();
    Some(blur)
}

fn hide_placeholder(el: &Element) -> Option<Animation> {
    el.unchecked_ref::<Animatable>()
        .animate(
            &object([("backgroundImage", js_sys::Array::of2(&"none".into(), &"none".into()).into())]),
            &object([("duration", 1.into()), ("fill", "both".into())]),
        )
        .ok()
}

fn cancel(animation: &mut Option<Animation>) {
    if let Some(animation) = animation.take() {
        animation.set_onfinish(None);
        animation.cancel();
    }
}

impl Reveal {
    /// Follows the state: blurred over the placeholder, becoming sharp, or only the picture.
    fn apply(&mut self) {
        let phase = self.state.phase();
        match phase {
            ImageRevealPhase::Placeholder if self.state.is_blurred() => {
                self.blur = self.blur.take().or_else(|| start_blur(&self.el));
            }
            ImageRevealPhase::Revealing => {
                self.blur = self.blur.take().or_else(|| start_blur(&self.el));
                if let (Some(blur), Some(on_event)) = (&self.blur, &self.on_event)
                    && blur.onfinish().is_none()
                {
                    blur.set_onfinish(Some(on_event.as_ref().unchecked_ref()));
                    let _ = blur.play();
                }
            }
            _ => cancel(&mut self.blur),
        }
        if phase == ImageRevealPhase::Placeholder || self.emulation_owns_bg {
            cancel(&mut self.uncovered);
        } else {
            self.uncovered = self.uncovered.take().or_else(|| hide_placeholder(&self.el));
        }
        if matches!(phase, ImageRevealPhase::Loaded | ImageRevealPhase::Error) {
            self.forget_events();
        }
    }

    /// Waits for the picture, unless the browser already has it.
    fn begin(&mut self, loaded: bool, reduced: bool) {
        self.forget_events();
        let generation = self.state.on_source_changed(true, reduced, loaded);
        if !loaded {
            let on_event = on_image_event(self.system, self.node, generation);
            for kind in IMAGE_EVENTS {
                let _ = self.el.add_event_listener_with_callback(kind, on_event.as_ref().unchecked_ref());
            }
            self.on_event = Some(on_event);
        }
        cancel(&mut self.blur);
        self.apply();
    }

    fn forget_events(&mut self) {
        if let Some(on_event) = self.on_event.take() {
            for kind in IMAGE_EVENTS {
                let _ = self.el.remove_event_listener_with_callback(kind, on_event.as_ref().unchecked_ref());
            }
        }
    }
}

impl Drop for Reveal {
    fn drop(&mut self) {
        self.forget_events();
        cancel(&mut self.blur);
        cancel(&mut self.uncovered);
    }
}

fn on_image_event(system: u64, node: NodeId, generation: u64) -> Closure<dyn FnMut(Event)> {
    Closure::new(move |ev: Event| {
        REVEALS.with(|cell| {
            let mut list = cell.borrow_mut();
            let Some(reveal) = list.iter_mut().find(|r| r.system == system && r.node == node) else {
                return;
            };
            match ev.type_().as_str() {
                "error" => {
                    reveal.state.on_load_error(generation);
                }
                "finish" => reveal.state.on_reveal_settled(generation),
                _ => {
                    reveal.state.on_load_complete(generation);
                }
            }
            reveal.apply();
        });
    })
}

/// Starts, continues or ends the blur-up of `node` after a commit.
pub(crate) fn sync(
    system: u64,
    node: NodeId,
    el: &Element,
    source: SourceSignature,
    enabled: bool,
    emulation_owns_bg: bool,
) {
    let Some(img) = el.dyn_ref::<HtmlImageElement>() else { return };
    REVEALS.with(|cell| {
        let mut list = cell.borrow_mut();
        let known = list.iter().position(|r| r.system == system && r.node == node);
        if !enabled {
            if let Some(i) = known {
                list.swap_remove(i);
            }
            return;
        }
        let reduced = nativeview_backend_web::table::reduce_animations::prefers_reduce_animations();
        let loaded = img.complete() && img.natural_width() > 0;
        if let Some(i) = known {
            if list[i].el == *img {
                let reveal = &mut list[i];
                reveal.emulation_owns_bg = emulation_owns_bg;
                if reveal.source != source {
                    reveal.source = source;
                    reveal.begin(loaded, reduced);
                    return;
                }
                reveal.state.set_reduced_motion(reduced);
                if loaded && reveal.state.phase() == ImageRevealPhase::Placeholder {
                    let generation = reveal.state.generation();
                    reveal.state.on_load_complete(generation);
                }
                reveal.apply();
                return;
            }
            list.swap_remove(i);
        }
        let mut reveal = Reveal {
            system,
            node,
            el: img.clone(),
            source,
            state: ImageRevealState::new(true, reduced),
            emulation_owns_bg,
            blur: None,
            uncovered: None,
            on_event: None,
        };
        reveal.begin(loaded, reduced);
        list.push(reveal);
    });
}

/// Ends the blur-up of the images that are gone or have another element.
pub(crate) fn after_commit(system: u64, live: &nativeview_abi::hash::HashMap<NodeId, Element>) {
    REVEALS.with(|cell| {
        cell.borrow_mut().retain(|r| {
            r.system != system
                || (r.el.is_connected() && live.get(&r.node).is_some_and(|el| el.is_same_node(Some(&r.el))))
        });
    });
}

/// Ends every blur-up of `system`.
pub(crate) fn dispose_system(system: u64) {
    REVEALS.with(|cell| cell.borrow_mut().retain(|r| r.system != system));
}
