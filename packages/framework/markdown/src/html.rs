//! Shared HTML semantics, `data-*` attributes, focusability, slot, and scroll container
//! modifiers used across `nativeview-markdown` and downstream shells such as `nativeview-docs`.

use nativeview_tables::tables::{DebugId, Interaction, ScrollAxes};
use nativeview_view::{
    table_effect, table_fn, AnyModifier, IntoProp, ModifierList, Node, ScrollProps,
};
use nativeview_web_html::{DataAttrList, HtmlDataAttrs, HtmlSemantics, SemanticElement};

/// Attaches a semantic HTML5 tag hint (`nativeview-web-html`) to a node.
#[inline]
pub fn html_semantic(element: SemanticElement) -> AnyModifier {
    AnyModifier::new(table_fn(move |tx, node| {
        tx.edit::<HtmlSemantics>(node).element(Some(element));
    }))
}

/// Attaches static `data-*` attribute pairs (`HtmlDataAttrs`) to a node.
#[inline]
pub fn html_data_attrs(pairs: Vec<(String, String)>) -> AnyModifier {
    AnyModifier::new(table_fn(move |tx, node| {
        if !pairs.is_empty() {
            tx.edit::<HtmlDataAttrs>(node)
                .entries(Some(&DataAttrList::from_pairs(pairs)));
        } else if tx.store().has::<HtmlDataAttrs>(node) {
            tx.detach::<HtmlDataAttrs>(node);
        }
    }))
}

/// Attaches reactive `data-*` attribute pairs (`HtmlDataAttrs`) to a node.
#[inline]
pub fn html_data_attrs_reactive<M>(
    prop: impl IntoProp<Vec<(String, String)>, M>,
) -> AnyModifier {
    AnyModifier::new(table_effect(prop, |tx, node, pairs| {
        if !pairs.is_empty() {
            tx.edit::<HtmlDataAttrs>(node)
                .entries(Some(&DataAttrList::from_pairs(pairs.clone())));
        } else if tx.store().has::<HtmlDataAttrs>(node) {
            tx.detach::<HtmlDataAttrs>(node);
        }
    }))
}

/// Emits `data-nv-hard-nav="true"` when `hard_nav` is `true` so external/non-SPA links retain
/// native browser navigation without being swallowed by hydrated `Press` click interception.
#[inline]
pub fn html_hard_nav_mod(hard_nav: bool) -> AnyModifier {
    if hard_nav {
        html_data_attrs(vec![("nv-hard-nav".to_owned(), "true".to_owned())])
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
/// is only attached on native hosts.
#[inline]
pub(crate) fn on_enter(node: Node, activate: impl Fn() + 'static) -> Node {
    #[cfg(not(target_arch = "wasm32"))]
    {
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
    #[cfg(target_arch = "wasm32")]
    {
        let _ = activate;
        node
    }
}
