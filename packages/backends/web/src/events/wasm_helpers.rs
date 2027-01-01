//! `wasm32` browser DOM event target, timestamp, ancestor walk, and listener RAII helpers.

use nativeview_abi::{NodeId, TimestampUs};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

pub use crate::document_host::{find_owned_by_id, owned_target};

/// The browser's `performance.now()` in milliseconds (`0.0` without a window).
pub fn performance_now_ms() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
}

/// Returns the browser `performance.now()` timestamp in microseconds.
pub fn now_us() -> TimestampUs {
    TimestampUs((performance_now_ms() * 1000.0) as u64)
}

/// `el.style` of an HTML or SVG element.
pub fn inline_style(el: &web_sys::Element) -> Option<web_sys::CssStyleDeclaration> {
    match el.dyn_ref::<web_sys::HtmlElement>() {
        Some(html) => Some(html.style()),
        None => el.dyn_ref::<web_sys::SvgElement>().map(web_sys::SvgElement::style),
    }
}

/// Replaces `el`'s inline style. Goes through CSSOM because a Content Security Policy without
/// `'unsafe-inline'` blocks the `style` attribute but not `style.cssText`.
pub fn set_style_text(el: &web_sys::Element, css: &str) {
    match inline_style(el) {
        Some(style) => style.set_css_text(css),
        None => {
            let _ = el.set_attribute("style", css);
        }
    }
}

/// Converts a DOM [`web_sys::EventTarget`] (element or text node) into its owning [`web_sys::Element`].
pub fn target_to_element(target: Option<web_sys::EventTarget>) -> Option<web_sys::Element> {
    let t = target?;
    if let Ok(el) = t.clone().dyn_into::<web_sys::Element>() {
        Some(el)
    } else if let Ok(node) = t.dyn_into::<web_sys::Node>() {
        node.parent_element()
    } else {
        None
    }
}

/// What a contact drags in the browser itself: the thumb of a slider, the time of a video.
const DRAGS: &str = "[data-nv-capture=primary],input[type=range],[data-nv-slider],video[controls],audio[controls]";
/// A mouse also selects the text of a field.
const SELECTS: &str = "input:not([type]),input[type=text],input[type=search],input[type=email],input[type=url],\
    input[type=tel],input[type=password],input[type=number],textarea,[contenteditable]:not([contenteditable=false])";

/// The element at or around `target` that drags by itself with a press of this kind. The press belongs to it as if it had
/// captured the pointer, so neither a gesture nor a navigator around it takes it. None if it is disabled, as nobody can
/// drag it then.
pub fn drag_owner(target: &web_sys::Element, is_mouse: bool) -> Option<web_sys::Element> {
    let around = |selector| target.closest(selector).ok().flatten();
    let owner = around(DRAGS).or_else(|| is_mouse.then(|| around(SELECTS)).flatten())?;
    owner.closest("[disabled],[aria-disabled=true]").ok().flatten().is_none().then_some(owner)
}

/// [`is_derived_click`](super::is_derived_click) of a `click` event.
pub fn derived_click(ev: &web_sys::Event) -> bool {
    let detail = ev.dyn_ref::<web_sys::MouseEvent>().map_or(0, |m| m.detail());
    super::is_derived_click(ev.is_trusted(), detail)
}

/// Focused element of the tree hosting `root`: the enclosing `ShadowRoot`'s active element when
/// `root` is mounted in Shadow DOM, else the owner document's (where `document.activeElement`
/// would only report the shadow host).
pub fn root_active_element(root: &web_sys::Element) -> Option<web_sys::Element> {
    let tree = root.get_root_node();
    match tree.dyn_ref::<web_sys::ShadowRoot>() {
        Some(shadow) => shadow.active_element(),
        None => root.owner_document()?.active_element(),
    }
}

/// An element with its node and everything around it that has one, innermost first.
pub type AncestorChain = Vec<(NodeId, web_sys::Element)>;

/// `data-nv-id` chain from `start` up to the surface mount `root`, innermost first. Empty when
/// `start` lies inside a nested surface (the walk meets another mount root first) or outside
/// `root`: every root listener resolves targets through here, so a surface never attributes a
/// nested island's events to its own nodes ([INV:web-surface-event-ownership]).
pub fn collect_ancestors(
    start: &web_sys::Element,
    root: &web_sys::Element,
) -> AncestorChain {
    let mut out = Vec::with_capacity(8);
    collect_ancestors_into(start, root, &mut out);
    out
}

/// [`collect_ancestors`] into a reused buffer (cleared first; left empty for a foreign mount).
pub fn collect_ancestors_into(
    start: &web_sys::Element,
    root: &web_sys::Element,
    out: &mut AncestorChain,
) {
    out.clear();
    if !for_each_owned_ancestor(start, root, |id, el| out.push((id, el.clone()))) {
        out.clear();
    }
}

/// `ev`'s target cast to `E` when it is the own element of a node (not something inside one),
/// with the owned ancestor chain (innermost first: `chain[0].0` is that node). Root listeners of
/// native-control plugins tell their nodes apart by that id in their Rust state, never by markers
/// read back from the element ([INV:web-no-dom-readback]).
pub fn node_element_target<E: JsCast>(
    ev: &web_sys::Event,
    root: &web_sys::Element,
) -> Option<(E, AncestorChain)> {
    let el = target_to_element(ev.target())?.dyn_into::<E>().ok()?;
    let el_ref: &web_sys::Element = el.unchecked_ref();
    let chain = collect_ancestors(el_ref, root);
    chain.first()?.1.is_same_node(Some(el_ref)).then_some((el, chain))
}

/// Index of the child of `container` that is or contains `target`: the inner children a plugin
/// renders into its node's element are identified by position, and what each one means stays in
/// the plugin's Rust state ([INV:web-no-dom-readback]).
pub fn owned_child_index(container: &web_sys::Element, target: &web_sys::Element) -> Option<usize> {
    let children = container.children();
    (0..children.length()).find(|&i| children.item(i).is_some_and(|c| c.contains(Some(target)))).map(|i| i as usize)
}

/// Visits every `data-nv-id` element from `start` up to `root` (leaf first); returns whether the
/// walk reached `root` without crossing a nested mount root (`false`: a foreign target, whose
/// visited elements the caller discards).
pub fn for_each_owned_ancestor(
    start: &web_sys::Element,
    root: &web_sys::Element,
    mut f: impl FnMut(NodeId, &web_sys::Element),
) -> bool {
    let mut cur = Some(start.clone());
    while let Some(el) = cur {
        let is_root = el.is_same_node(Some(root));
        if !is_root && el.has_attribute(crate::document_host::MOUNT_ROOT_ATTR) {
            return false;
        }
        if let Some(id) = el
            .get_attribute("data-nv-id")
            .and_then(|raw| crate::key_events::parse_dom_node_id(&raw))
        {
            f(id, &el);
        }
        if is_root {
            return true;
        }
        cur = el.parent_element();
    }
    false
}

const PROJECTED_ACTIVE: &str = "data-nv-active";

/// Applies the `:active` style rules of `target`'s node and its ancestors, taking them from
/// whatever held them (`None`: from everything under `root`). The browser keeps its own `:active`
/// on the element a contact went down on; a press-drag-release surface moves it to the element
/// the contact is over (`[data-nv-active]` in the compiled rules).
pub fn project_active(root: &web_sys::Element, target: Option<&web_sys::Element>) {
    let _ = root.remove_attribute(PROJECTED_ACTIVE);
    if let Ok(held) = root.query_selector_all("[data-nv-active]") {
        for el in (0..held.length()).filter_map(|i| held.item(i)?.dyn_into::<web_sys::Element>().ok()) {
            let _ = el.remove_attribute(PROJECTED_ACTIVE);
        }
    }
    if let Some(target) = target {
        let mut blocked = false;
        let _ = for_each_owned_ancestor(target, root, |_, node| {
            if node.has_attribute("disabled")
                || node.has_attribute("inert")
                || node.get_attribute("aria-disabled").as_deref() == Some("true")
            {
                blocked = true;
            }
        });
        if !blocked {
            let _ = for_each_owned_ancestor(target, root, |_, node| {
                let _ = node.set_attribute(PROJECTED_ACTIVE, "");
            });
        }
    }
}

/// RAII guard removing a registered DOM event listener automatically on drop.
pub struct DomListenerGuard {
    target: web_sys::EventTarget,
    name: &'static str,
    capture: bool,
    cb: Closure<dyn Fn(web_sys::Event)>,
}

impl DomListenerGuard {
    /// Adds `cb` for `name` on `target` until the guard drops.
    pub fn attach(
        target: web_sys::EventTarget,
        name: &'static str,
        capture: bool,
        cb: Closure<dyn Fn(web_sys::Event)>,
    ) -> Self {
        let _ = target.add_event_listener_with_callback_and_bool(
            name,
            cb.as_ref().unchecked_ref(),
            capture,
        );
        Self {
            target,
            name,
            capture,
            cb,
        }
    }
}

impl DomListenerGuard {
    /// [`Self::attach`] with `passive: false`: `cb` may call `preventDefault()` even where browsers
    /// default the event (`wheel`, `touchmove`) to passive.
    pub fn attach_active(
        target: web_sys::EventTarget,
        name: &'static str,
        cb: Closure<dyn Fn(web_sys::Event)>,
    ) -> Self {
        Self::attach_with(target, name, false, false, cb)
    }

    /// [`Self::attach`] with explicit `capture` and `passive` options (`passive: false` lets `cb`
    /// call `preventDefault()` on events browsers default to passive).
    pub fn attach_with(
        target: web_sys::EventTarget,
        name: &'static str,
        capture: bool,
        passive: bool,
        cb: Closure<dyn Fn(web_sys::Event)>,
    ) -> Self {
        let opts = web_sys::AddEventListenerOptions::new();
        opts.set_passive(passive);
        opts.set_capture(capture);
        let _ = target.add_event_listener_with_callback_and_add_event_listener_options(
            name,
            cb.as_ref().unchecked_ref(),
            &opts,
        );
        Self { target, name, capture, cb }
    }
}

impl Drop for DomListenerGuard {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback_and_bool(
            self.name,
            self.cb.as_ref().unchecked_ref(),
            self.capture,
        );
    }
}
