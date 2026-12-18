//! Live `object-view-box` emulation for browsers without it ([`crate::framing`]): one lazily
//! created `ResizeObserver` and one `load` listener re-place every tracked `<img>` when its size or
//! natural size changes. Elements are tracked only while they show a partial view box in such a
//! browser, so the observer costs nothing elsewhere.
//!
//! The placement is measured from layout, so it lives in a [`LiveInlineCss`]: applied through
//! CSSOM when measured and re-emitted by `write_inline_css`, so the core's inline-style writes
//! keep it ([INV:web-plugin-dom-ownership]) without reading `style` back
//! ([INV:web-no-dom-readback]).

use std::cell::RefCell;

use nativeview_backend_web::table_system::css_lock::LiveInlineCss;
use nativeview_image::Framing;
use nativeview_store::NodeId;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{
    Element, Event, HtmlImageElement, ResizeObserver, ResizeObserverBoxOptions, ResizeObserverEntry,
    ResizeObserverOptions,
};

use crate::framing::{emulation_values, Measured, EMULATION_PROPS};

struct Tracked {
    system: u64,
    node: NodeId,
    el: HtmlImageElement,
    framing: Framing,
    border_box: (f32, f32),
}

struct Emulation {
    observer: ResizeObserver,
    _on_resize: Closure<dyn FnMut(js_sys::Array)>,
    on_load: Closure<dyn FnMut(Event)>,
    tracked: Vec<Tracked>,
}

thread_local! {
    static STATE: RefCell<Option<Emulation>> = const { RefCell::new(None) };
    static LIVE_CSS: LiveInlineCss = LiveInlineCss::new();
}

fn init() -> Option<Emulation> {
    let on_resize = Closure::<dyn FnMut(js_sys::Array)>::new(|entries: js_sys::Array| {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let Some(em) = s.as_mut() else { return };
            for i in 0..entries.length() {
                let Ok(entry) = entries.get(i).dyn_into::<ResizeObserverEntry>() else { continue };
                let target = entry.target();
                let target: &wasm_bindgen::JsValue = target.as_ref();
                let Some(t) = em.tracked.iter_mut().find(|t| AsRef::<wasm_bindgen::JsValue>::as_ref(&t.el) == target) else {
                    continue;
                };
                let sizes = entry.border_box_size();
                if let Ok(size) = sizes.get(0).dyn_into::<web_sys::ResizeObserverSize>() {
                    t.border_box = (size.inline_size() as f32, size.block_size() as f32);
                }
                apply(t);
            }
        });
    });
    let on_load = Closure::<dyn FnMut(Event)>::new(|event: Event| {
        let Some(target) = event.target().and_then(|t| t.dyn_into::<HtmlImageElement>().ok()) else { return };
        STATE.with(|s| {
            if let Some(t) = s.borrow_mut().as_mut().and_then(|em| em.tracked.iter_mut().find(|t| t.el == target)) {
                apply(t);
            }
        });
    });
    let observer = ResizeObserver::new(on_resize.as_ref().unchecked_ref()).ok()?;
    Some(Emulation { observer, _on_resize: on_resize, on_load, tracked: Vec::new() })
}

/// A computed length in px: border and padding widths are layout, which the browser owns.
fn px(style: &web_sys::CssStyleDeclaration, prop: &str) -> f32 {
    style
        .get_property_value(prop)
        .ok()
        .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
        .unwrap_or(0.0)
}

/// Re-places `t`: measures border and author padding (with the emulation's padding removed), then
/// writes [`EMULATION_PROPS`], or clears them while the image has no natural size yet or nothing
/// of it is visible.
fn apply(t: &mut Tracked) {
    LIVE_CSS.with(|css| {
        for &prop in &EMULATION_PROPS[..4] {
            css.remove(t.system, t.node, &t.el, prop);
        }
        let Some(computed) = web_sys::window().and_then(|w| w.get_computed_style(&t.el).ok().flatten()) else { return };
        let side = |f: &dyn Fn(&str) -> String| ["top", "right", "bottom", "left"].map(|s| px(&computed, &f(s)));
        let border = side(&|s| format!("border-{s}-width"));
        let padding = side(&|s| format!("padding-{s}"));
        if t.border_box == (0.0, 0.0) {
            t.border_box = (t.el.offset_width() as f32, t.el.offset_height() as f32);
        }
        let m = Measured {
            border_box: t.border_box,
            border,
            padding,
            natural: (t.el.natural_width() as f32, t.el.natural_height() as f32),
        };
        match emulation_values(t.framing, m, &t.el.current_src()) {
            Some(values) => {
                for (&prop, value) in EMULATION_PROPS.iter().zip(values.iter()) {
                    css.set(t.system, t.node, &t.el, prop, value);
                }
            }
            None => {
                for &prop in &EMULATION_PROPS[4..] {
                    css.remove(t.system, t.node, &t.el, prop);
                }
            }
        }
    });
}

/// Starts, updates or (for a whole-image view box, or a browser with `object-view-box`) stops
/// emulating `framing` on `el`, the `<img>` of `node` in the surface of `system`.
pub(crate) fn sync(system: u64, node: NodeId, el: &Element, framing: Framing) {
    let native = nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::ObjectViewBox);
    let Some(img) = el.dyn_ref::<HtmlImageElement>() else { return };
    if native || framing.view_box.is_full() {
        release(img);
        return;
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.is_none() {
            *s = init();
        }
        let Some(em) = s.as_mut() else { return };
        if let Some(t) = em.tracked.iter_mut().find(|t| t.el == *img) {
            t.framing = framing;
            apply(t);
            return;
        }
        let opts = ResizeObserverOptions::new();
        opts.set_box(ResizeObserverBoxOptions::BorderBox);
        em.observer.observe_with_options(img, &opts);
        let _ = img.add_event_listener_with_callback("load", em.on_load.as_ref().unchecked_ref());
        let mut t = Tracked { system, node, el: img.clone(), framing, border_box: (0.0, 0.0) };
        apply(&mut t);
        em.tracked.push(t);
    });
}

/// The emulation's declarations for `node`, so the core's inline-style write keeps them.
pub(crate) fn write_inline_css(system: u64, node: NodeId, out: &mut String) {
    LIVE_CSS.with(|css| css.write_css(system, node, out));
}

fn untrack(em: &mut Emulation, i: usize) -> Tracked {
    let t = em.tracked.swap_remove(i);
    em.observer.unobserve(&t.el);
    let _ = t.el.remove_event_listener_with_callback("load", em.on_load.as_ref().unchecked_ref());
    t
}

fn release(img: &HtmlImageElement) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(em) = s.as_mut() else { return };
        if let Some(i) = em.tracked.iter().position(|t| t.el == *img) {
            let t = untrack(em, i);
            LIVE_CSS.with(|css| {
                for &prop in &EMULATION_PROPS {
                    css.remove(t.system, t.node, &t.el, prop);
                }
            });
        }
    });
}

/// After a live commit: drops elements that left the document.
pub(crate) fn after_commit() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(em) = s.as_mut() else { return };
        let mut i = 0;
        while i < em.tracked.len() {
            if em.tracked[i].el.is_connected() {
                i += 1;
            } else {
                let t = untrack(em, i);
                LIVE_CSS.with(|css| css.forget(t.system, t.node));
            }
        }
    });
}
