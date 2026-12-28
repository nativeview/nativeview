//! Shared HTML semantics, `data-*` attributes, focusability, slot, and scroll container
//! modifiers used across `nativeview-markdown` and downstream shells such as `nativeview-docs`.

use nativeview_tables::tables::{DebugId, Interaction, ScrollAxes};
use nativeview_view::{table_fn, AnyModifier, IntoProp, ModifierList, Node, ScrollProps};
#[cfg(feature = "web-dom")]
use nativeview_view::table_effect;
#[cfg(feature = "web-dom")]
use nativeview_web_html::{DataAttrList, HtmlDataAttrs, HtmlSemantics};
use nativeview_web_html::SemanticElement;

/// Attaches a semantic HTML5 tag hint (`nativeview-web-html`) to a node on `web-dom` builds.
/// On non-`web-dom` targets (native / WASM guest), this is a zero-allocation no-op.
#[inline]
pub fn html_semantic(element: SemanticElement) -> AnyModifier {
    #[cfg(feature = "web-dom")]
    {
        AnyModifier::new(table_fn(move |tx, node| {
            tx.edit::<HtmlSemantics>(node).element(Some(element));
        }))
    }
    #[cfg(not(feature = "web-dom"))]
    {
        let _ = element;
        AnyModifier::new(())
    }
}

/// Attaches `<details>` semantic metadata and reactively drives `HtmlSemantics::open` on
/// `web-dom` builds so SSR and live DOM keep the `open` attribute in sync with disclosure state.
/// On non-`web-dom` targets (native / WASM guest), attaches zero effects and never evaluates
/// `open`.
#[inline]
pub fn html_details_open<M>(open: impl IntoProp<bool, M>) -> AnyModifier {
    #[cfg(feature = "web-dom")]
    {
        AnyModifier::new(table_effect(open, |tx, node, is_open| {
            tx.edit::<HtmlSemantics>(node)
                .element(Some(SemanticElement::Details))
                .open(*is_open);
        }))
    }
    #[cfg(not(feature = "web-dom"))]
    {
        let _ = open;
        AnyModifier::new(())
    }
}

/// Attaches static `data-*` attribute pairs (`HtmlDataAttrs`) to a node on `web-dom` builds.
/// On non-`web-dom` targets (native / WASM guest), this is a no-op with zero wire overhead.
/// Prefer [`html_data_attrs_static`] or [`html_data_attrs_with`] to avoid allocating `pairs`
/// before calling on non-`web-dom` builds.
#[inline]
pub fn html_data_attrs(pairs: Vec<(String, String)>) -> AnyModifier {
    #[cfg(feature = "web-dom")]
    {
        AnyModifier::new(table_fn(move |tx, node| {
            if !pairs.is_empty() {
                tx.edit::<HtmlDataAttrs>(node)
                    .entries(Some(&DataAttrList::from_pairs(pairs)));
            } else if tx.store().has::<HtmlDataAttrs>(node) {
                tx.detach::<HtmlDataAttrs>(node);
            }
        }))
    }
    #[cfg(not(feature = "web-dom"))]
    {
        let _ = pairs;
        AnyModifier::new(())
    }
}

/// Attaches static `data-*` attribute pairs on `web-dom` builds; zero allocations and zero wire
/// overhead on non-`web-dom` targets.
#[inline]
pub fn html_data_attrs_static(pairs: &[(&str, &str)]) -> AnyModifier {
    #[cfg(feature = "web-dom")]
    {
        if pairs.is_empty() {
            return AnyModifier::new(());
        }
        let owned: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        html_data_attrs(owned)
    }
    #[cfg(not(feature = "web-dom"))]
    {
        let _ = pairs;
        AnyModifier::new(())
    }
}

/// Lazily builds and attaches static `data-*` attribute pairs on `web-dom` builds; never invokes
/// `f` on non-`web-dom` targets (zero allocations, zero wire overhead).
#[inline]
pub fn html_data_attrs_with(f: impl FnOnce() -> Vec<(String, String)>) -> AnyModifier {
    #[cfg(feature = "web-dom")]
    {
        html_data_attrs(f())
    }
    #[cfg(not(feature = "web-dom"))]
    {
        let _ = f;
        AnyModifier::new(())
    }
}

/// Attaches reactive `data-*` attribute pairs (`HtmlDataAttrs`) to a node on `web-dom` builds.
/// On non-`web-dom` targets, attaches zero reactive effects and never evaluates `prop`.
#[inline]
pub fn html_data_attrs_reactive<M>(
    prop: impl IntoProp<Vec<(String, String)>, M>,
) -> AnyModifier {
    #[cfg(feature = "web-dom")]
    {
        AnyModifier::new(table_effect(prop, |tx, node, pairs| {
            if !pairs.is_empty() {
                tx.edit::<HtmlDataAttrs>(node)
                    .entries(Some(&DataAttrList::from_pairs(pairs.clone())));
            } else if tx.store().has::<HtmlDataAttrs>(node) {
                tx.detach::<HtmlDataAttrs>(node);
            }
        }))
    }
    #[cfg(not(feature = "web-dom"))]
    {
        let _ = prop;
        AnyModifier::new(())
    }
}

/// Emits `data-nv-hard-nav="true"` when `hard_nav` is `true` so external/non-SPA links retain
/// native browser navigation without being swallowed by hydrated `Press` click interception.
#[inline]
pub fn html_hard_nav_mod(hard_nav: bool) -> AnyModifier {
    if hard_nav {
        html_data_attrs_static(&[("nv-hard-nav", "true")])
    } else {
        AnyModifier::new(())
    }
}

/// Marks a pressable node as keyboard-focusable (`Interaction::focusable = true`).
#[inline]
pub fn focusable_mod() -> AnyModifier {
    AnyModifier::new(table_fn(|tx, node| {
        tx.edit::<Interaction>(node).focusable(true);
    }))
}

/// Sets `DebugId::slot` (emitted as `data-slot` on Web DOM) on any component accepting `with:`.
#[inline]
pub fn data_slot_mod(slot: &'static str) -> ModifierList {
    ModifierList::new().with(table_fn(move |tx, node| {
        tx.edit::<DebugId>(node).slot(slot);
    }))
}

/// Standard vertical scroll container modifier.
#[inline]
pub fn scroll_y() -> ScrollProps {
    ScrollProps::new().axes(ScrollAxes::Vertical)
}

/// Activates `activate` on an unmodified, non-repeating `Enter` `KeyDown` of a focused link-like
/// node, stopping propagation. Web anchors synthesize a click on `Enter` natively, so the listener
/// is only attached on non-Web hosts.
#[inline]
pub(crate) fn on_enter(node: Node, activate: impl Fn() + 'static) -> Node {
    if nativeview_style::PlatformKind::runtime().is_web() {
        return node;
    }
    node.on_event::<Interaction>(nativeview_abi::InteractionEvent::KeyDown, move |cx| {
        let ev = cx.event();
        if ev.key() == "Enter"
            && !ev.repeat()
            && !ev.is_composing()
            && !ev.meta()
            && !ev.ctrl()
            && !ev.alt()
            && !ev.shift()
        {
            cx.stop_propagation();
            activate();
        }
    })
}

/// Activates `activate` on an unmodified, non-repeating `Enter` or `Space` `KeyDown` of a
/// focused button-like node (such as `<summary>`), stopping propagation. Web `<summary>`
/// synthesizes a click on `Enter`/`Space` natively, so the listener is only attached on non-Web
/// hosts.
#[inline]
pub(crate) fn on_activate(node: Node, activate: impl Fn() + 'static) -> Node {
    if nativeview_style::PlatformKind::runtime().is_web() {
        return node;
    }
    node.on_event::<Interaction>(nativeview_abi::InteractionEvent::KeyDown, move |cx| {
        if cx.target() != cx.current_target() {
            return;
        }
        if nativeview_ui::parts::is_activation_key(cx.event()) {
            cx.stop_propagation();
            activate();
        }
    })
}
