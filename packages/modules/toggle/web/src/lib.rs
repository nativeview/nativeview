//! Web DOM & SSR adapter for `nve-toggle` (`WebTableSystem`).
//!
//! Syncs `role="switch"`, `aria-checked`, `aria-disabled`, `aria-label`, and
//! `data-nve-toggle-checked` without overriding the element tag or touching child nodes, so
//! attaching `nve.toggle` onto `nve-ui::Switch` preserves its interactive fallback children.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt::Write as _;

use nve_backend_web::html::write_attr;
use nve_backend_web::{WebSystemCommitCtx, WebTableSystem};
use nve_store::{NodeId, NodeStore, NveTable, Rgba, TableSlot};
use nve_tables::tables::{Accessibility, Interaction};
use nve_toggle::Toggle;

/// `WebTableSystem` plugin for [`Toggle`] (`nve.toggle`).
#[derive(Debug, Default, Clone, Copy)]
pub struct ToggleWebSystem;

impl ToggleWebSystem {
    fn write_tint_var(tint: Option<Rgba>, out: &mut String) {
        if let Some(c) = tint {
            let a = f32::from(c.a()) / 255.0;
            let _ = write!(out, "--nve-toggle-tint:rgba({},{},{},{a:.3});", c.r(), c.g(), c.b());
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

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<Toggle>(node) else {
            return;
        };
        let a11y = store.try_row::<Accessibility>(node);
        let interaction = store.try_row::<Interaction>(node);
        let checked_str = if row.checked() { "true" } else { "false" };

        if a11y.as_ref().and_then(|a| a.role()).is_none() {
            write_attr("role", "switch", out);
        }
        if a11y.as_ref().and_then(|a| a.checked()).is_none() {
            write_attr("aria-checked", checked_str, out);
        }
        if row.disabled() && !interaction.as_ref().is_some_and(|i| i.disabled()) {
            write_attr("aria-disabled", "true", out);
        }
        let label = row.label();
        if !label.is_empty() && a11y.as_ref().is_none_or(|a| a.label().is_empty()) {
            write_attr("aria-label", label, out);
        }
        write_attr("data-nve-toggle-checked", checked_str, out);
        if row.disabled() {
            write_attr("data-nve-toggle-disabled", "true", out);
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
        let a11y = store.try_row::<Accessibility>(node);
        let interaction = store.try_row::<Interaction>(node);
        let checked_str = if row.checked() { "true" } else { "false" };

        if a11y.as_ref().and_then(|a| a.role()).is_none() {
            ctx.set_attr(node, "role", "switch");
        }
        ctx.set_attr(node, "aria-checked", checked_str);
        ctx.set_attr(node, "data-nve-toggle-checked", checked_str);

        if row.disabled() {
            ctx.set_attr(node, "aria-disabled", "true");
            ctx.set_attr(node, "data-nve-toggle-disabled", "true");
        } else {
            if !interaction.as_ref().is_some_and(|i| i.disabled()) {
                ctx.remove_attr(node, "aria-disabled");
            }
            ctx.remove_attr(node, "data-nve-toggle-disabled");
        }

        let label = row.label();
        if !label.is_empty() && a11y.as_ref().is_none_or(|a| a.label().is_empty()) {
            ctx.set_attr(node, "aria-label", label);
        } else if a11y.as_ref().is_none_or(|a| a.label().is_empty()) {
            ctx.remove_attr(node, "aria-label");
        }

        let mut css = String::new();
        Self::write_tint_var(row.tint(), &mut css);
        ctx.set_inline_css(node, css);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_web::WebBackend;
    use nve_engine::StoreBackend;
    use nve_store::ChangeSet;
    use nve_tables::tables::{AriaRole, AriaTriState, TextContent};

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

        // Emulate `nve-ui::Switch` attaching `Accessibility` + visual child + `Toggle`.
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
        assert!(html.contains("data-nve-toggle-checked=\"true\""), "{html}");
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
        assert!(attrs.iter().any(|(k, v)| k == "data-nve-toggle-checked" && v == "false"));
        assert!(!attrs.iter().any(|(k, _)| k == "aria-disabled"));
    }
}
