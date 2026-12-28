//! Just-in-time DOM focusable snapshot (`getBoundingClientRect` on keypress only), focus-trap
//! scoping, DOM focus, and scroll-into-view for the `wasm32` controller. Every decision is a
//! pure [`crate::rules`] call over facts read here.


use js_sys::{Function, Reflect};
use nativeview_backend_web::parse_dom_node_id;
use nativeview_backend_web::wasm::document;
use nativeview_tv::{
    FocusDirection, NodeId, SpatialFocusEngine, SpatialFocusGroupId, SpatialFocusNode, SpatialRect,
    TextInputContext,
};
use wasm_bindgen::{JsCast, JsValue};

use crate::rules::{
    ActivationFacts, BackDialogDismissFacts, BackOverlayOutcome, BackOverlayRank,
    BackPlainOverlayFacts, DomFocus, FocusableFacts, TrapFacts, UNAVAILABLE_SELECTOR,
    can_dismiss_popover, is_hidden_visibility, is_laid_out, is_text_like_input_type,
    non_dialog_overlay_selector, parse_overlay_order, pick_topmost_back_overlay,
    should_synthetically_dismiss_back,
};
use crate::{ActivationTarget, SelectActivation};

/// Focusable NV nodes. Comma list instead of `:is()` / complex `:not()` for the Chromium 56-79
/// engines shipped by Tizen and webOS TVs; [`FocusableFacts`] filters the matches.
const FOCUSABLE_SELECTOR: &str = "a[href][data-nv-id],button[data-nv-id],input[data-nv-id],\
    select[data-nv-id],textarea[data-nv-id],summary[data-nv-id],[tabindex][data-nv-id],\
    [contenteditable][data-nv-id]";
/// Open dialogs, searched in the whole document by Back overlay dismissal.
const DIALOG_TRAP_SELECTOR: &str = "dialog[open]";
/// Navigation focus-trap candidates, searched inside the surface only: a foreign modal outside
/// it (e.g. a third-party consent `<dialog>`) keeps the browser's own keyboard handling.
const TRAP_SELECTOR: &str = "dialog[open],[aria-modal=true],[data-nv-focus-trap]";
const GROUP_ATTR: &str = "data-nv-focus-group";
const GROUP_SELECTOR: &str = "[data-nv-focus-group]";
const NEXT_ATTRS: [(FocusDirection, &str); 4] = [
    (FocusDirection::Up, "data-nv-next-up"),
    (FocusDirection::Down, "data-nv-next-down"),
    (FocusDirection::Left, "data-nv-next-left"),
    (FocusDirection::Right, "data-nv-next-right"),
];

/// Last collected focusables, parallel to the engine's arena (buffers reused across moves).
#[derive(Default)]
pub(crate) struct DomFocusables {
    root: Option<web_sys::Element>,
    elements: Vec<(NodeId, web_sys::Element)>,
}

impl DomFocusables {
    /// The surface root (seeded at install from the mount root, refreshed per key). Without one
    /// (an unmounted backend) nothing is navigable: never the whole document.
    pub(crate) fn set_root(&mut self, root: &web_sys::Element) {
        if self.root.as_ref() != Some(root) {
            self.root = Some(root.clone());
        }
    }

    /// Replaces the engine's nodes with the current layout of every eligible focusable inside
    /// [`Self::scope`]. `focused` is the node focus leaves (its `data-nv-next-*` are read).
    pub(crate) fn collect(&mut self, engine: &mut SpatialFocusEngine, focused: Option<NodeId>) {
        self.elements.clear();
        let scope = self.scope();
        let list = scope
            .as_ref()
            .and_then(|s| s.query_selector_all(FOCUSABLE_SELECTOR).ok());
        let len = list.as_ref().map_or(0, web_sys::NodeList::length);
        let style_source = web_sys::window();
        engine.set_viewport(viewport());
        let elements = &mut self.elements;
        engine.replace_nodes((0..len).filter_map(|i| {
            let el: web_sys::Element = list.as_ref()?.item(i)?.dyn_into().ok()?;
            let node = focusable_node(&el, scope.as_ref()?, style_source.as_ref()?, focused)?;
            elements.push((node.id, el));
            Some(node)
        }));
    }

    /// The highest-[`TrapFacts::rank`]ed active trap in the surface (ties: the later one in
    /// document order), else the surface root.
    ///
    /// Returns `None` when DOM focus is inside a foreign element outside `root` or an active
    /// foreign modal `<dialog>` is open outside `root`, so host/third-party modals keep
    /// browser-native arrow handling without `preventDefault()`.
    fn scope(&self) -> Option<web_sys::Element> {
        let root = self.root.clone()?;
        let (window, focused) = (web_sys::window(), focused_element());
        if focused.as_ref().is_some_and(|f| !root.contains(Some(f)))
            || has_foreign_modal(&root, window.as_ref())
        {
            return None;
        }
        let traps = root.query_selector_all(TRAP_SELECTOR).ok();
        let mut best: Option<(u8, web_sys::Element)> = None;
        for i in 0..traps.as_ref().map_or(0, web_sys::NodeList::length) {
            let Some(el) = traps
                .as_ref()
                .and_then(|l| l.item(i))
                .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            else {
                continue;
            };
            if let Some(rank) = active_trap_rank(&el, window.as_ref(), focused.as_ref())
                && best.as_ref().is_none_or(|(top, _)| rank >= *top)
            {
                best = Some((rank, el));
            }
        }
        Some(best.map_or(root, |(_, el)| el))
    }

    pub(crate) fn element(&self, node: NodeId) -> Option<web_sys::Element> {
        self.elements
            .iter()
            .find(|(id, _)| *id == node)
            .map(|(_, el)| el.clone())
            .or_else(|| element_for_node(self.root.as_ref()?, node))
    }

    /// The element a Select on `node` activates: looked up inside the active scope (never
    /// behind a modal) and only when [`ActivationFacts::is_activatable`] (the same
    /// availability and layout rules as navigation).
    pub(crate) fn activation_target(&self, node: NodeId) -> Option<web_sys::Element> {
        let el = element_for_node(&self.scope()?, node)?;
        let (tag, tabindex) = (el.tag_name(), el.get_attribute("tabindex"));
        let facts = ActivationFacts {
            tag: &tag,
            tabindex: tabindex.as_deref(),
            disabled: el.has_attribute("disabled") || el.matches(":disabled").unwrap_or(false),
            unavailable: has_ancestor(&el, UNAVAILABLE_SELECTOR),
            laid_out: web_sys::window().is_some_and(|w| laid_out(&el, &w)),
        };
        facts.is_activatable().then_some(el)
    }
}

/// `document.activeElement`, `None` when nothing (or only `<body>` / `<html>`) holds focus.
fn focused_element() -> Option<web_sys::Element> {
    let doc = document()?;
    let active = doc.active_element()?;
    let document_level = doc.body().is_some_and(|b| {
        let body: &web_sys::Element = b.as_ref();
        *body == active
    }) || doc.document_element().as_ref() == Some(&active);
    (!document_level).then_some(active)
}

fn is_visibility_hidden(el: &web_sys::Element, window: &web_sys::Window) -> bool {
    window
        .get_computed_style(el)
        .ok()
        .flatten()
        .and_then(|s| s.get_property_value("visibility").ok())
        .is_some_and(|v| is_hidden_visibility(&v))
}

fn laid_out(el: &web_sys::Element, window: &web_sys::Window) -> bool {
    let r = el.get_bounding_client_rect();
    is_laid_out(r.width() as f32, r.height() as f32, || {
        is_visibility_hidden(el, window)
    })
}

fn has_ancestor(el: &web_sys::Element, selector: &str) -> bool {
    el.closest(selector).ok().flatten().is_some()
}

/// Layout viewport in client coordinates (the space of `getBoundingClientRect`).
fn viewport() -> Option<SpatialRect> {
    let root = document()?.document_element()?;
    Some(SpatialRect::new(
        0.0,
        0.0,
        root.client_width() as f32,
        root.client_height() as f32,
    ))
}

/// True when an active modal `<dialog>` sits outside `root` (e.g. a host consent dialog).
fn has_foreign_modal(root: &web_sys::Element, window: Option<&web_sys::Window>) -> bool {
    let Some(list) = document().and_then(|d| d.query_selector_all(DIALOG_TRAP_SELECTOR).ok())
    else {
        return false;
    };
    (0..list.length()).any(|i| {
        let Some(el) = list.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else {
            return false;
        };
        !root.contains(Some(&el)) && active_trap_rank(&el, window, None).is_some()
    })
}

/// [`TrapFacts::rank`] of `el`, `None` when it is not an active trap.
fn active_trap_rank(
    el: &web_sys::Element,
    window: Option<&web_sys::Window>,
    focused: Option<&web_sys::Element>,
) -> Option<u8> {
    let attr = |name| el.get_attribute(name);
    let (role, aria_modal, focus_trap) =
        (attr("role"), attr("aria-modal"), attr("data-nv-focus-trap"));
    let facts = TrapFacts {
        open_dialog: el.tag_name() == "DIALOG" && el.has_attribute("open"),
        modal: el.matches(":modal").ok(),
        role: role.as_deref(),
        aria_modal: aria_modal.as_deref(),
        focus_trap: focus_trap.as_deref(),
        inert_or_hidden: has_ancestor(el, "[inert],[hidden]"),
        laid_out: window.is_some_and(|w| laid_out(el, w)),
        contains_focus: focused.is_some_and(|f| el.contains(Some(f))),
    };
    facts.is_active().then(|| facts.rank())
}

fn focusable_node(
    el: &web_sys::Element,
    scope: &web_sys::Element,
    window: &web_sys::Window,
    focused: Option<NodeId>,
) -> Option<SpatialFocusNode> {
    let id = parse_dom_node_id(&el.get_attribute("data-nv-id")?)?;
    let tag = el.tag_name();
    let (tabindex, contenteditable) = (
        el.get_attribute("tabindex"),
        el.get_attribute("contenteditable"),
    );
    let input_type = el
        .dyn_ref::<web_sys::HtmlInputElement>()
        .map(web_sys::HtmlInputElement::type_);
    let facts = FocusableFacts {
        tag: &tag,
        has_href: el.has_attribute("href"),
        input_type: input_type.as_deref().unwrap_or_default(),
        tabindex: tabindex.as_deref(),
        contenteditable: contenteditable.as_deref(),
        disabled: el.matches(":disabled").unwrap_or(false),
        unavailable: has_ancestor(el, UNAVAILABLE_SELECTOR),
    };
    if !facts.is_focusable() {
        return None;
    }
    let r = el.get_bounding_client_rect();
    let rect = SpatialRect::new(
        r.left() as f32,
        r.top() as f32,
        r.width() as f32,
        r.height() as f32,
    );
    // `display: none` / collapsed (0x0) and `visibility: hidden` never take focus.
    if !rect.is_valid()
        || !is_laid_out(rect.width, rect.height, || is_visibility_hidden(el, window))
    {
        return None;
    }
    let mut node = SpatialFocusNode::new(id, rect);
    // Only groups inside the scope: a modal's items never overwrite a background shelf's memory.
    if let Some(group) = el.closest(GROUP_SELECTOR).ok().flatten()
        && scope.contains(Some(&group))
    {
        let name = group.get_attribute(GROUP_ATTR).unwrap_or_default();
        node = node.with_group(SpatialFocusGroupId(
            nativeview_hash::xxh64(name.as_bytes(), 0) as u32
        ));
    }
    // Explicit neighbors only matter for the node focus moves away from.
    if focused == Some(id) {
        for (direction, attr) in NEXT_ATTRS {
            if let Some(target) = el
                .get_attribute(attr)
                .and_then(|dom_id| explicit_target(&dom_id))
            {
                node = node.with_next(direction, target);
            }
        }
    }
    Some(node)
}

/// `data-nv-next-*` names a DOM element id; resolve it to that element's NV node.
fn explicit_target(dom_id: &str) -> Option<NodeId> {
    let el = document()?.get_element_by_id(dom_id)?;
    parse_dom_node_id(&el.get_attribute("data-nv-id")?)
}

fn element_for_node(scope: &web_sys::Element, node: NodeId) -> Option<web_sys::Element> {
    scope
        .query_selector(&format!("[data-nv-id=\"{}\"]", node.raw()))
        .ok()
        .flatten()
}

/// Node holding DOM focus (`document.activeElement`'s nearest `data-nv-id`).
pub(crate) fn active_node() -> Option<NodeId> {
    let active = document()?.active_element()?;
    let owner = active.closest("[data-nv-id]").ok()??;
    parse_dom_node_id(&owner.get_attribute("data-nv-id")?)
}

/// Blurs the focused element (Back inside a text control closes the on-screen keyboard).
pub(crate) fn blur_active() {
    if let Some(active) = document().and_then(|d| d.active_element())
        && let Some(html) = active.dyn_ref::<web_sys::HtmlElement>()
    {
        let _ = html.blur();
    }
}

/// Classifies `document.activeElement` for non-keyboard Back inputs (gamepad `B`) so pressing `B`
/// inside a focused text control blurs it first before dismissing overlays or popping routes.
pub(crate) fn active_text_input() -> TextInputContext {
    let Some(el) = document().and_then(|d| d.active_element()) else {
        return TextInputContext::None;
    };
    if el.dyn_ref::<web_sys::HtmlTextAreaElement>().is_some() {
        return TextInputContext::MultiLine;
    }
    if let Some(input) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        return TextInputContext::from_flags(is_text_like_input_type(&input.type_()), false);
    }
    let editable = el
        .dyn_ref::<web_sys::HtmlElement>()
        .is_some_and(|h| h.is_content_editable());
    TextInputContext::from_flags(editable, editable)
}

fn dialog_can_dismiss(dialog: &web_sys::HtmlDialogElement, modal: bool) -> bool {
    let el: &web_sys::Element = dialog.as_ref();
    let rect = el.get_bounding_client_rect();
    let closed_by = el.get_attribute("closedby");
    BackDialogDismissFacts {
        open: dialog.open(),
        modal,
        closed_by: closed_by.as_deref(),
        inert_or_hidden: has_ancestor(el, "[inert],[hidden]"),
        rendered: rect.width() > 0.0 || rect.height() > 0.0,
    }
    .can_dismiss()
}

/// Plain overlay selector safe on every Chromium version (including Chromium 56–113 Smart TVs).
const PLAIN_OVERLAY_SELECTOR: &str = "[data-nv-overlay=open]";
/// Close-request DOM event bridged by `nativeview-web-html-web` into `Custom { name: "close" }`.
const CLOSE_REQUEST_EVENT: &str = "nvcloserequest";

enum BackCandidateAction {
    DialogDismiss(web_sys::HtmlDialogElement),
    PopoverDismiss(web_sys::Element),
    PlainDismiss(web_sys::Element),
    Blocked,
}

fn query_non_dialog_overlays(doc: &web_sys::Document, supports_popover: bool) -> Option<web_sys::NodeList> {
    let sel = non_dialog_overlay_selector(supports_popover);
    doc.query_selector_all(sel)
        .ok()
        .or_else(|| supports_popover.then(|| doc.query_selector_all(PLAIN_OVERLAY_SELECTOR).ok()).flatten())
}

fn classify_plain_overlay(el: &web_sys::Element) -> Option<BackCandidateAction> {
    if el.tag_name() == "DIALOG" {
        return None;
    }
    let has_popover = el.has_attribute("popover");
    let plain_promoted = el.has_attribute("data-nv-plain-popover");
    let native_manual_popover = has_popover
        && !plain_promoted
        && el
            .get_attribute("popover")
            .is_some_and(|m| m.trim().eq_ignore_ascii_case("manual"));
    if has_popover && !plain_promoted && !native_manual_popover {
        return None;
    }
    let overlay_state = el.get_attribute("data-nv-overlay");
    let close_policy = el.get_attribute("data-nv-overlay-close");
    let modal = el.get_attribute("aria-modal").as_deref() == Some("true")
        || el
            .get_attribute("data-nv-focus-trap")
            .is_some_and(|v| !v.trim().eq_ignore_ascii_case("false"));
    let rect = el.get_bounding_client_rect();
    let facts = BackPlainOverlayFacts {
        overlay_state: overlay_state.as_deref(),
        close_policy: close_policy.as_deref(),
        modal,
        native_manual_popover,
        inert_or_hidden: has_ancestor(el, "[inert],[hidden]"),
        rendered: rect.width() > 0.0 || rect.height() > 0.0,
    };
    if facts.can_dismiss() {
        Some(BackCandidateAction::PlainDismiss(el.clone()))
    } else if facts.blocks_back() {
        Some(BackCandidateAction::Blocked)
    } else {
        None
    }
}

/// Evaluates top-layer overlays (`<dialog open>`, `[popover]:popover-open`, and plain
/// `[data-nv-overlay="open"]` rows) in top-layer show order (`data-nv-overlay-order`, falling
/// back to modal-nesting and document order when unstamped) on `Back` before the app handler runs.
pub(crate) fn handle_back_overlay(key: &str) -> BackOverlayOutcome {
    let Some(doc) = document() else {
        return BackOverlayOutcome::NoOverlay;
    };
    let window = web_sys::window();
    let synthetic = should_synthetically_dismiss_back(key);
    let supports_popover = nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::Popover);

    let mut ranks: Vec<BackOverlayRank> = Vec::new();
    let mut actions: Vec<BackCandidateAction> = Vec::new();
    let mut modal_dialogs: Vec<web_sys::Element> = Vec::new();

    if let Some(dialogs) = doc.query_selector_all(DIALOG_TRAP_SELECTOR).ok() {
        for i in 0..dialogs.length() {
            let Some(el) = dialogs.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else {
                continue;
            };
            let Some(dialog) = el.dyn_ref::<web_sys::HtmlDialogElement>() else {
                continue;
            };
            let is_modal = active_trap_rank(&el, window.as_ref(), None).is_some();
            if is_modal {
                modal_dialogs.push(el.clone());
            }
            let order = parse_overlay_order(el.get_attribute("data-nv-overlay-order").as_deref());
            if dialog_can_dismiss(dialog, is_modal) {
                ranks.push(BackOverlayRank::new(order, if is_modal { 2 } else { 0 }, i as usize));
                actions.push(BackCandidateAction::DialogDismiss(dialog.clone()));
            } else if is_modal {
                ranks.push(BackOverlayRank::new(order, 2, i as usize));
                actions.push(BackCandidateAction::Blocked);
            }
        }
    }

    if let Some(list) = query_non_dialog_overlays(&doc, supports_popover) {
        for i in 0..list.length() {
            let Some(el) = list.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else {
                continue;
            };
            let action = if let Some(plain_action) = classify_plain_overlay(&el) {
                plain_action
            } else if supports_popover
                && el.matches("[popover]:popover-open").unwrap_or(false)
                && can_dismiss_popover(
                    el.get_attribute("popover").as_deref(),
                    has_ancestor(&el, "[inert],[hidden]"),
                )
            {
                BackCandidateAction::PopoverDismiss(el.clone())
            } else {
                continue;
            };
            let inside_modal = modal_dialogs.iter().any(|m| m.contains(Some(&el)));
            let order = parse_overlay_order(el.get_attribute("data-nv-overlay-order").as_deref());
            ranks.push(BackOverlayRank::new(order, if inside_modal { 3 } else { 1 }, i as usize));
            actions.push(action);
        }
    }

    let Some(best_idx) = pick_topmost_back_overlay(&ranks) else {
        return BackOverlayOutcome::NoOverlay;
    };
    match &actions[best_idx] {
        BackCandidateAction::Blocked => BackOverlayOutcome::BlockedByModal,
        BackCandidateAction::DialogDismiss(dialog) => {
            if !synthetic {
                return BackOverlayOutcome::DeferNativeEscape;
            }
            dialog.close();
            BackOverlayOutcome::Dismissed
        }
        BackCandidateAction::PopoverDismiss(el) => {
            if !synthetic {
                return BackOverlayOutcome::DeferNativeEscape;
            }
            if let Some(hide) = method(el, "hidePopover")
                && hide.call0(el).is_ok()
            {
                BackOverlayOutcome::Dismissed
            } else {
                BackOverlayOutcome::NoOverlay
            }
        }
        BackCandidateAction::PlainDismiss(el) => {
            if !synthetic {
                return BackOverlayOutcome::DeferNativeEscape;
            }
            if let Ok(ev) = web_sys::Event::new(CLOSE_REQUEST_EVENT)
                && el.dispatch_event(&ev).is_ok()
            {
                BackOverlayOutcome::Dismissed
            } else {
                BackOverlayOutcome::NoOverlay
            }
        }
    }
}

fn holds_dom_focus(el: &web_sys::Element) -> bool {
    document().and_then(|d| d.active_element()).as_ref() == Some(el)
}

fn dom_focus_of(el: &web_sys::Element) -> DomFocus {
    match focused_element() {
        None => DomFocus::Nothing,
        Some(active) if active == *el => DomFocus::Target,
        Some(_) => DomFocus::Elsewhere,
    }
}

/// `scrollIntoView` options and CSSOM `scroll-behavior` shipped together (Chromium 61); older
/// TV engines (Tizen 3-4: Chromium 47-56) coerce the options object to `true` (align to top).
fn supports_scroll_into_view_options() -> bool {
    nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::SmoothScroll)
}

/// Scrolls every scroll container of `el` the minimum needed to show it.
fn reveal(el: &web_sys::Element) {
    if supports_scroll_into_view_options() {
        let opts = web_sys::ScrollIntoViewOptions::new();
        opts.set_block(web_sys::ScrollLogicalPosition::Nearest);
        opts.set_inline(web_sys::ScrollLogicalPosition::Nearest);
        el.scroll_into_view_with_scroll_into_view_options(&opts);
    } else if let Some(if_needed) = method(el, "scrollIntoViewIfNeeded") {
        let _ = if_needed.call1(el, &JsValue::FALSE);
    } else {
        el.scroll_into_view_with_bool(false);
    }
}

fn method(obj: &JsValue, name: &str) -> Option<Function> {
    Reflect::get(obj, &JsValue::from_str(name))
        .ok()?
        .dyn_into()
        .ok()
}

impl ActivationTarget for web_sys::Element {
    fn activation(&self, key: &str) -> SelectActivation {
        let input_type = self
            .dyn_ref::<web_sys::HtmlInputElement>()
            .map(web_sys::HtmlInputElement::type_)
            .unwrap_or_default();
        let aria_expanded = self
            .get_attribute("aria-expanded")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
        SelectActivation::for_target(
            key,
            &self.tag_name(),
            &input_type,
            dom_focus_of(self),
            aria_expanded,
        )
    }

    fn click(&self) {
        if let Some(html) = self.dyn_ref::<web_sys::HtmlElement>() {
            html.click();
        }
    }

    /// `HTMLSelectElement.showPicker()` (Chromium 121+); throws without user activation.
    fn show_picker(&self) -> bool {
        let Some(show) = method(self, "showPicker") else {
            return false;
        };
        if !holds_dom_focus(self) && !self.focus_and_reveal() {
            return false;
        }
        show.call0(self).is_ok()
    }

    fn focus_and_reveal(&self) -> bool {
        let Some(html) = self.dyn_ref::<web_sys::HtmlElement>() else {
            return false;
        };
        let opts = web_sys::FocusOptions::new();
        opts.set_prevent_scroll(true);
        let _ = html.focus_with_options(&opts);
        let landed = holds_dom_focus(self);
        if landed {
            reveal(self);
        }
        landed
    }
}
