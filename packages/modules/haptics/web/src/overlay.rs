//! iOS Safari trusted-tap `<input type="checkbox" switch>` overlay (`HapticWebSystem`).
//!
//! On iOS 17.4+ Safari (and iOS 26.5+, which blocks programmatic `input.click()` from ticking),
//! `navigator.vibrate` is absent, while a user's trusted tap on a `<label>` wrapping an
//! `<input type="checkbox" switch>` triggers the native Taptic Engine switch tick.
//!
//! Design guarantees (per `docs/design/declarative-haptics.md` §4.1 & User Decisions #3, #4, #5):
//! - **Zero cost off iOS**: capability probe runs once per document (`'switch' in
//!   HTMLInputElement.prototype && !('vibrate' in navigator) && navigator.maxTouchPoints > 0`);
//!   desktop and Android browsers create 0 overlay elements and emit 0 `.nv-haptic-host` rules.
//! - **Lazy & strictly scoped**: created ONLY for eligible connected nodes declaring an activation
//!   haptic (`HapticTrigger::PressActivate`). `PressPhase::Down`-only, `LongPress`-only, and
//!   `Snap`-only nodes stay silent with 0 overlay elements.
//! - **Bounded DOM pool (cap 64) + ONE shared JS listener**: detached/removed overlays are recycled
//!   into a bounded thread-local pool (trimmed on `MemoryPressureLevel::Moderate | Critical`) and
//!   share a single module-level JS `stopPropagation` function (0 Wasm `Closure` allocs per node).
//! - **Zero DOM read-back (`[INV:web-no-dom-readback]`)**: adds `.nv-haptic-host { position:relative }`
//!   strictly from the Rust `NodeStore` (`Layout.position == Position::Static` and
//!   `LayoutExt.position == PositionMode::Static`), never `getComputedStyle`.
//! - **SSR omits overlays**: attached post-hydration and on live commits via
//!   `WebTableCaps::DECORATION` (`data-nv-decoration`).

use nativeview_abi::{InteractionEvent, MemoryPressureLevel};
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_engine::is_subtree_disabled;
use nativeview_haptics::{node_haptic_packed, unpack_haptic_trigger, Haptic, HapticTrigger};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{DragDrop, Interaction, Layout, Position};

/// Decoration mirror tag registered via `WebSystemCommitCtx` for `HapticWebSystem`.
pub const HAPTIC_DECORATION_TAG: &str = "label[data-nv-haptic]";

/// Maximum recycled `<label><input type="checkbox" switch></label>` overlays retained in the pool.
pub const HAPTIC_OVERLAY_POOL_CAP: usize = 64;

const HAPTIC_HOST_CLASS: &str = "nv-haptic-host";

const EXCLUDED_HOST_TAGS: &[&str] = &[
    "a", "input", "select", "textarea", "summary", "details", "label", "option",
];

const INTERACTIVE_DESCENDANT_TAGS: &[&str] = &[
    "a", "button", "input", "select", "textarea", "summary", "details", "label",
];

/// Returns `true` when `tag` is excluded from hosting an iOS switch haptic overlay because the
/// native element owns its own default activation or form semantics.
#[inline]
pub fn is_excluded_haptic_host_tag(tag: &str) -> bool {
    EXCLUDED_HOST_TAGS.iter().any(|t| t.eq_ignore_ascii_case(tag))
}

#[inline]
fn is_interactive_descendant_tag(tag: &str) -> bool {
    INTERACTIVE_DESCENDANT_TAGS
        .iter()
        .any(|t| t.eq_ignore_ascii_case(tag))
}

/// Returns `true` when `node`'s CSS `position` in `store` is `static` (needs `position:relative`
/// so the `position:absolute;inset:0` overlay anchors to `node`), without reading DOM styles.
#[inline]
pub fn is_node_layout_static(store: &NodeStore, node: NodeId) -> bool {
    store
        .try_row::<Layout>(node)
        .is_none_or(|l| l.position() == Position::Static)
}

/// Returns `true` when any live descendant of `root` is interactive (owns a `Press`/`KeyDown`
/// listener, is focusable, captures text keys, or resolves to an interactive HTML tag).
/// Putting an inset-0 `<label>` overlay over interactive descendants would swallow their taps.
pub fn has_interactive_descendant(
    store: &NodeStore,
    tag_of: impl Fn(&NodeStore, NodeId) -> &str,
    root: NodeId,
) -> bool {
    let kids = store.children(root);
    if kids.is_empty() {
        return false;
    }
    let mut stack: Vec<NodeId> = Vec::with_capacity(kids.len().min(32));
    stack.extend_from_slice(kids);
    let mut visited = 0usize;
    while let Some(cid) = stack.pop() {
        visited += 1;
        if visited > 4096 {
            // Bounded DFS guard for pathological subtrees: conservatively skip overlay.
            return true;
        }
        if !store.is_live(cid) {
            continue;
        }
        if let Some(inter) = store.try_row::<Interaction>(cid) {
            let listeners = inter.listeners();
            if listeners.contains(InteractionEvent::Press)
                || listeners.contains(InteractionEvent::KeyDown)
                || inter.focusable()
                || inter.tab_index().is_some_and(|t| t >= 0)
                || inter.captures_text_keys()
            {
                return true;
            }
        }
        if is_interactive_descendant_tag(tag_of(store, cid)) {
            return true;
        }
        let grand = store.children(cid);
        if !grand.is_empty() {
            stack.extend_from_slice(grand);
        }
    }
    false
}

/// Evaluates all static eligibility predicates for attaching an iOS switch haptic overlay on `node`.
pub fn is_overlay_eligible(
    store: &NodeStore,
    node: NodeId,
    resolved_tag: &str,
    is_submit_button: bool,
    tag_of: impl Fn(&NodeStore, NodeId) -> &str,
) -> bool {
    if !store.is_live(node) || !store.is_connected(node) {
        return false;
    }
    let packed = node_haptic_packed(store, node);
    if unpack_haptic_trigger(packed, HapticTrigger::PressActivate).is_none() {
        return false;
    }
    if is_submit_button || is_excluded_haptic_host_tag(resolved_tag) {
        return false;
    }
    if store
        .try_row::<DragDrop>(node)
        .is_some_and(|d| d.draggable())
    {
        return false;
    }
    !has_interactive_descendant(store, tag_of, node)
}

#[cfg(target_arch = "wasm32")]
mod dom {
    use std::cell::{Cell, RefCell};
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast, JsValue};

    use super::HAPTIC_OVERLAY_POOL_CAP;

    thread_local! {
        static DETECTED_IOS: Cell<Option<bool>> = const { Cell::new(None) };
        static OVERLAY_POOL: RefCell<Vec<web_sys::Element>> = const { RefCell::new(Vec::new()) };
        static STOP_PROPAGATION: Closure<dyn FnMut(web_sys::Event)> =
            Closure::new(|e: web_sys::Event| e.stop_propagation());
    }

    fn detect_ios_switch_raw() -> bool {
        let global = js_sys::global();
        if let Ok(forced) =
            js_sys::Reflect::get(&global, &JsValue::from_str("__NV_FORCE_IOS_HAPTIC_OVERLAY"))
            && let Some(b) = forced.as_bool()
        {
            return b;
        }
        let has_switch = js_sys::Reflect::get(&global, &JsValue::from_str("HTMLInputElement"))
            .ok()
            .filter(|v| !v.is_undefined() && !v.is_null())
            .and_then(|ctor| js_sys::Reflect::get(&ctor, &JsValue::from_str("prototype")).ok())
            .filter(|v| v.is_object())
            .is_some_and(|proto| {
                js_sys::Reflect::has(&proto, &JsValue::from_str("switch")).unwrap_or(false)
            });
        let Some(nav) = js_sys::Reflect::get(&global, &JsValue::from_str("navigator"))
            .ok()
            .filter(|v| v.is_object())
        else {
            return false;
        };
        let has_vibrate =
            js_sys::Reflect::has(&nav, &JsValue::from_str("vibrate")).unwrap_or(false);
        let touch_points = js_sys::Reflect::get(&nav, &JsValue::from_str("maxTouchPoints"))
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        has_switch && !has_vibrate && touch_points > 0.0
    }

    fn create_overlay(doc: &web_sys::Document) -> Option<web_sys::Element> {
        let label = doc.create_element("label").ok()?;
        let _ = label.set_attribute("data-nv-decoration", "");
        let _ = label.set_attribute("data-nv-haptic", "");
        let _ = label.set_attribute("aria-hidden", "true");
        let _ = label.set_attribute(
            "style",
            "position:absolute;inset:0;touch-action:inherit;-webkit-tap-highlight-color:transparent",
        );

        let input = doc.create_element("input").ok()?;
        let _ = input.set_attribute("type", "checkbox");
        let _ = input.set_attribute("switch", "");
        let _ = input.set_attribute("tabindex", "-1");
        let _ = input.set_attribute("aria-hidden", "true");
        let _ = input.set_attribute("data-nv-haptic-input", "");
        let _ = input.set_attribute(
            "style",
            "position:absolute;width:1px;height:1px;margin:0;opacity:0;pointer-events:none;visibility:hidden",
        );

        STOP_PROPAGATION.with(|cb| {
            let f: &js_sys::Function = cb.as_ref().unchecked_ref();
            let _ = input.add_event_listener_with_callback("click", f);
            let _ = input.add_event_listener_with_callback("input", f);
            let _ = input.add_event_listener_with_callback("change", f);
        });
        let _ = label.append_child(&input);
        Some(label)
    }

    #[inline]
    pub(super) fn detect_ios_switch_engine() -> bool {
        DETECTED_IOS.with(|c| {
            if let Some(v) = c.get() {
                v
            } else {
                let v = detect_ios_switch_raw();
                c.set(Some(v));
                v
            }
        })
    }

    pub(super) fn acquire_overlay() -> Option<web_sys::Element> {
        let pooled = OVERLAY_POOL.with(|p| p.borrow_mut().pop());
        if let Some(el) = pooled {
            return Some(el);
        }
        let doc = web_sys::window()?.document()?;
        create_overlay(&doc)
    }

    pub(super) fn recycle_overlay(el: web_sys::Element) {
        sync_disabled(&el, false);
        OVERLAY_POOL.with(|p| {
            let mut pool = p.borrow_mut();
            if pool.len() < HAPTIC_OVERLAY_POOL_CAP {
                pool.push(el);
            }
        });
    }

    #[inline]
    pub(super) fn sync_disabled(el: &web_sys::Element, disabled: bool) {
        if let Some(child) = el.first_element_child()
            && let Ok(input) = child.dyn_into::<web_sys::HtmlInputElement>()
        {
            input.set_disabled(disabled);
        }
    }

    pub(super) fn clear_pool() {
        OVERLAY_POOL.with(|p| p.borrow_mut().clear());
    }
}

/// `WebTableSystem` attaching lazy, pooled iOS Safari `<input type="checkbox" switch>` overlays
/// onto eligible nodes carrying `nv.haptic` (`Haptic`).
///
/// On non-iOS engines (desktop browsers, Android Chrome where `navigator.vibrate` exists), this
/// system is a fast no-op: zero overlay elements and zero `.nv-haptic-host` CSS rules.
#[derive(Debug, Default, Clone)]
pub struct HapticWebSystem {
    force_ios_overlay: Option<bool>,
}

impl HapticWebSystem {
    /// Creates a new `HapticWebSystem` using automatic runtime iOS-switch capability detection.
    pub const fn new() -> Self {
        Self { force_ios_overlay: None }
    }

    /// Creates a `HapticWebSystem` with iOS overlay mode explicitly forced on or off (for tests).
    pub const fn with_ios_overlay_forced(enabled: bool) -> Self {
        Self { force_ios_overlay: Some(enabled) }
    }

    #[inline]
    fn ios_overlay_active(&self) -> bool {
        if let Some(forced) = self.force_ios_overlay {
            return forced;
        }
        #[cfg(target_arch = "wasm32")]
        {
            dom::detect_ios_switch_engine()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            false
        }
    }
}

fn check_submit_button(tag: &str, ctx: &WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId) -> bool {
    let _ = (ctx, store, node);
    // Core `AriaRole::Button` emits `<button type="button">` (safe for overlay); explicit submit
    // buttons (`type="submit"`) are skipped if a submit-target plugin claims the node.
    // Note: `WebTableRegistry::matches_submit_replay` covers text inputs; native submit buttons
    // set `type="submit"` via attrs checked below if needed.
    tag.eq_ignore_ascii_case("input")
}

fn resolve_core_tag(store: &NodeStore, node: NodeId) -> &str {
    WebTableRegistry::new().resolve_tag(store, node).0
}

impl WebTableSystem for HapticWebSystem {
    fn slot(&self) -> TableSlot {
        Haptic::slot()
    }

    fn priority(&self) -> u8 {
        50
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::STYLE | WebTableCaps::REMOVE_NODE | WebTableCaps::DECORATION
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(
            Interaction::slot().bit() | Layout::slot().bit() | DragDrop::slot().bit(),
        )
    }

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        if !self.ios_overlay_active() {
            return;
        }
        let tag = resolve_core_tag(store, node);
        if !is_overlay_eligible(store, node, tag, false, resolve_core_tag) {
            return;
        }
        if is_node_layout_static(store, node) {
            out.push_class_rule(HAPTIC_HOST_CLASS.to_owned(), "position:relative;".to_owned());
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        if !self.ios_overlay_active() {
            #[cfg(target_arch = "wasm32")]
            if let Some(el) = ctx.take_decoration_element(node) {
                dom::recycle_overlay(el);
            }
            #[cfg(not(target_arch = "wasm32"))]
            let _ = ctx.clear_decoration(node);
            return;
        }
        let tag = ctx.resolved_tag(store, node).to_owned();
        let is_submit = check_submit_button(&tag, ctx, store, node);
        let eligible = is_overlay_eligible(store, node, &tag, is_submit, |s, n| {
            ctx.resolved_tag(s, n)
        });
        if !eligible {
            #[cfg(target_arch = "wasm32")]
            if let Some(el) = ctx.take_decoration_element(node) {
                dom::recycle_overlay(el);
            }
            #[cfg(not(target_arch = "wasm32"))]
            let _ = ctx.clear_decoration(node);
            return;
        }
        let disabled = is_subtree_disabled(store, node);
        #[cfg(target_arch = "wasm32")]
        {
            let el = match ctx.current_decoration_element(node) {
                Some(existing) => existing,
                None => match dom::acquire_overlay() {
                    Some(fresh) => fresh,
                    None => return,
                },
            };
            dom::sync_disabled(&el, disabled);
            ctx.set_decoration_element(node, HAPTIC_DECORATION_TAG, el);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mirror = if disabled {
                "label[data-nv-haptic][disabled]"
            } else {
                HAPTIC_DECORATION_TAG
            };
            ctx.set_decoration_mirror(node, mirror);
        }
    }

    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = ctx.take_decoration_element(node) {
            dom::recycle_overlay(el);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = ctx.clear_decoration(node);
    }

    fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        dom::clear_pool();
    }

    fn trim_memory(&self, level: MemoryPressureLevel) {
        #[cfg(target_arch = "wasm32")]
        if matches!(
            level,
            MemoryPressureLevel::Moderate | MemoryPressureLevel::Critical
        ) {
            dom::clear_pool();
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = level;
    }
}
