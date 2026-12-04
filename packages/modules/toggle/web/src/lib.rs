//! Web DOM & SSR adapter for `nativeview-toggle` (`WebTableSystem`).
//!
//! Syncs `role="switch"`, `aria-checked`, `aria-disabled`, `aria-label`, and
//! `data-nv-toggle-checked` without overriding the element tag or touching child nodes, so
//! attaching `nv.toggle` onto `nativeview-ui::Switch` preserves its interactive fallback children.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt::Write as _;

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Interaction};
use nativeview_toggle::Toggle;

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreToggleAttrs {
    role: bool,
    checked: bool,
    disabled: bool,
    label: bool,
}

impl CoreToggleAttrs {
    #[inline]
    fn resolve(store: &NodeStore, node: NodeId) -> Self {
        let a11y = (node != NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        let interaction = store.try_row::<Interaction>(node);
        Self {
            role: a11y.as_ref().and_then(|a| a.role()).is_some(),
            checked: a11y.as_ref().and_then(|a| a.checked()).is_some(),
            disabled: interaction.as_ref().is_some_and(|i| i.disabled()),
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
        }
    }
}

/// `WebTableSystem` plugin for [`Toggle`] (`nv.toggle`).
#[derive(Debug, Default, Clone, Copy)]
pub struct ToggleWebSystem;

impl ToggleWebSystem {
    fn write_tint_var(tint: Option<Rgba>, out: &mut String) {
        if let Some(c) = tint {
            let a = f32::from(c.a()) / 255.0;
            let _ = write!(out, "--nv-toggle-tint:rgba({},{},{},{a:.3});", c.r(), c.g(), c.b());
        }
    }
}

impl WebTableSystem for ToggleWebSystem {
    fn slot(&self) -> TableSlot {
        Toggle::slot()
    }

    fn priority(&self) -> u8 {
        110
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS | WebTableCaps::INLINE_CSS
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Accessibility::slot().bit() | Interaction::slot().bit())
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<Toggle>(node) else {
            return;
        };
        let core = CoreToggleAttrs::resolve(store, node);
        let checked_str = if row.checked() { "true" } else { "false" };

        if !core.role {
            write_attr("role", "switch", out);
        }
        if !core.checked {
            write_attr("aria-checked", checked_str, out);
        }
        if !core.disabled && row.disabled() {
            write_attr("aria-disabled", "true", out);
        }
        let label = row.label();
        if !core.label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        write_attr("data-nv-toggle-checked", checked_str, out);
        if row.disabled() {
            write_attr("data-nv-toggle-disabled", "true", out);
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if let Some(row) = store.try_row::<Toggle>(node) {
            Self::write_tint_var(row.tint(), out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Toggle>(node) else {
            return;
        };
        let core = CoreToggleAttrs::resolve(store, node);
        let checked_str = if row.checked() { "true" } else { "false" };

        ctx.sync_fallback_attr(node, "role", core.role, Some("switch"));
        ctx.sync_fallback_attr(node, "aria-checked", core.checked, Some(checked_str));
        ctx.sync_fallback_attr(
            node,
            "aria-disabled",
            core.disabled,
            row.disabled().then_some("true"),
        );
        let label = row.label();
        ctx.sync_fallback_attr(
            node,
            "aria-label",
            core.label,
            (!label.is_empty()).then_some(label),
        );

        ctx.set_attr(node, "data-nv-toggle-checked", checked_str);
        if row.disabled() {
            ctx.set_attr(node, "data-nv-toggle-disabled", "true");
        } else {
            ctx.remove_attr(node, "data-nv-toggle-disabled");
        }

        let mut css = String::new();
        Self::write_tint_var(row.tint(), &mut css);
        ctx.set_inline_css(node, css);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_store::ChangeSet;
    use nativeview_tables::tables::{AriaRole, AriaTriState, TextContent};

    #[test]
    fn toggle_web_syncs_attrs_and_preserves_switch_children_without_duplicate_aria() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let standalone = tx.create();
        let switch_node = tx.create();
        let thumb_child = tx.create();

        tx.edit::<Toggle>(standalone)
            .checked(true)
            .disabled(true)
            .label("Wi-Fi")
            .tint(Some(Rgba::rgb(52, 199, 89)));

        // Emulate `nativeview-ui::Switch` attaching `Accessibility` + visual child + `Toggle`.
        tx.edit::<Accessibility>(switch_node)
            .role(Some(AriaRole::Switch))
            .checked(Some(AriaTriState::False))
            .label("Dark mode");
        tx.edit::<Toggle>(switch_node)
            .checked(false)
            .disabled(false)
            .label("Dark mode");
        tx.edit::<TextContent>(thumb_child).text("thumb");
        tx.set_children(switch_node, &[thumb_child]);
        tx.set_children(NodeId::ROOT, &[standalone, switch_node]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ToggleWebSystem);
        let html = web.render_html(&store);
        assert!(html.contains("role=\"switch\""), "{html}");
        assert!(html.contains("aria-checked=\"true\""), "{html}");
        assert!(html.contains("aria-disabled=\"true\""), "{html}");
        assert!(html.contains("aria-label=\"Wi-Fi\""), "{html}");
        assert!(html.contains("data-nv-toggle-checked=\"true\""), "{html}");
        assert!(html.contains(">thumb<"), "must preserve Switch fallback children: {html}");
        assert_eq!(
            html.matches("aria-label=\"Dark mode\"").count(),
            1,
            "must not duplicate Accessibility aria-label in SSR: {html}"
        );

        // Live commit updates checked & clears disabled cleanly.
        web.commit(&store, &changes).expect("commit");
        let mut tx2 = store.tx();
        tx2.edit::<Toggle>(standalone).checked(false).disabled(false);
        let mut changes2 = ChangeSet::default();
        tx2.commit_into(&mut changes2);
        web.commit(&store, &changes2).expect("commit toggle update");
        let attrs = web.renderer().plugin_attrs(standalone);
        assert!(attrs.iter().any(|(k, v)| k == "aria-checked" && v == "false"));
        assert!(attrs.iter().any(|(k, v)| k == "data-nv-toggle-checked" && v == "false"));
        assert!(!attrs.iter().any(|(k, _)| k == "aria-disabled"));

        // Core `Accessibility` on `switch_node` owns role/aria-checked/aria-label (not in plugin_attrs).
        let sw_attrs = web.renderer().plugin_attrs(switch_node);
        assert!(!sw_attrs.iter().any(|(k, _)| k == "role" || k == "aria-checked" || k == "aria-label"));

        // When core `Accessibility` + `Interaction` later take ownership of `standalone`,
        // `watches_slot` triggers `ToggleWebSystem::commit_node` to relinquish plugin ownership.
        let mut tx3 = store.tx();
        tx3.edit::<Accessibility>(standalone)
            .role(Some(AriaRole::Checkbox))
            .checked(Some(AriaTriState::Mixed))
            .label("Core Wi-Fi");
        tx3.edit::<Interaction>(standalone).disabled(true);
        tx3.edit::<Toggle>(standalone).disabled(true);
        let mut changes3 = ChangeSet::default();
        tx3.commit_into(&mut changes3);
        web.commit(&store, &changes3).expect("core takes ownership");
        let after_core = web.renderer().plugin_attrs(standalone);
        assert!(
            !after_core.iter().any(|(k, _)| matches!(
                k.as_str(),
                "role" | "aria-checked" | "aria-disabled" | "aria-label"
            )),
            "core must take clean precedence over plugin attrs: {after_core:?}"
        );
        let html_after = web.render_html(&store);
        assert_eq!(html_after.matches("role=\"checkbox\"").count(), 1, "{html_after}");
        assert_eq!(html_after.matches("aria-checked=\"mixed\"").count(), 1, "{html_after}");
        assert_eq!(html_after.matches("aria-disabled=\"true\"").count(), 1, "{html_after}");

        // Detaching core `Accessibility` + `Interaction` restores plugin-owned ARIA automatically.
        let mut tx4 = store.tx();
        tx4.detach::<Accessibility>(standalone);
        tx4.detach::<Interaction>(standalone);
        let mut changes4 = ChangeSet::default();
        tx4.commit_into(&mut changes4);
        web.commit(&store, &changes4).expect("core detaches");
        let restored = web.renderer().plugin_attrs(standalone);
        assert!(restored.iter().any(|(k, v)| k == "role" && v == "switch"));
        assert!(restored.iter().any(|(k, v)| k == "aria-checked" && v == "false"));
        assert!(restored.iter().any(|(k, v)| k == "aria-disabled" && v == "true"));
        assert!(restored.iter().any(|(k, v)| k == "aria-label" && v == "Wi-Fi"));
    }
}
