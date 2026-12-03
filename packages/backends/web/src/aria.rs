//! Single canonical 22-field WAI-ARIA emitter shared identically by SSR
//! ([`crate::table_system::write_core_ssr_attrs`]) and live `wasm32` DOM (`wasm_dom.rs`) so
//! server-rendered markup and hydrated/live DOM attributes can never drift.

use nve_abi::num::{format_f64, format_u64};
use nve_store::{NodeId, NodeStore};
pub use nve_tables::tables::ALL_TABLE_SEMANTICS_ATTRS;
use nve_tables::tables::{Accessibility, AriaHasPopup, AriaRelations, TableSemantics};

/// Canonical WAI-ARIA `aria-haspopup` attribute token.
#[inline]
pub const fn aria_haspopup_str(v: AriaHasPopup) -> &'static str {
    v.as_aria_str()
}

/// Exhaustive ordered list of every HTML attribute governed by the 22 fields of [`Accessibility`].
pub const ALL_ACCESSIBILITY_ATTRS: [&str; 25] = [
    "role", "aria-level", "aria-modal", "aria-live", "aria-orientation",
    "aria-autocomplete", "aria-haspopup", "aria-checked", "aria-selected", "aria-expanded",
    "aria-pressed", "aria-hidden", "aria-invalid", "aria-multiselectable", "aria-busy",
    "aria-label", "aria-description", "aria-valuetext", "aria-valuenow", "aria-valuemin",
    "aria-valuemax", "aria-controls", "aria-labelledby", "aria-describedby", "aria-activedescendant",
];

/// Visits every present WAI-ARIA attribute for `id`'s [`Accessibility`] row (all 22 fields,
/// including all 4 [`AriaRelations`] ID-ref attributes) and [`TableSemantics`] row in canonical order.
pub fn visit_accessibility_attrs(
    store: &NodeStore,
    id: NodeId,
    emit: impl FnMut(&'static str, &str),
) {
    visit_aria_attrs_scoped(store, id, None, emit);
}

/// Visits every present WAI-ARIA attribute for `id`, prefixing the 4 [`AriaRelations`] IDREF
/// attributes with `id_scope` when `Some` ([INV:web-multi-surface-isolation]).
pub fn visit_aria_attrs_scoped(
    store: &NodeStore,
    id: NodeId,
    id_scope: Option<&str>,
    mut emit: impl FnMut(&'static str, &str),
) {
    let mut num_buf = [0u8; 24];

    if let Some(a11y) = store.try_row::<Accessibility>(id) {
        if let Some(role) = a11y.role() {
            emit("role", role.as_aria_str());
        }
        if let Some(level) = a11y.level() {
            emit("aria-level", format_u64(&mut num_buf, u64::from(level)));
        }
        if a11y.modal() {
            emit("aria-modal", "true");
        }
        if let Some(live) = a11y.live() {
            emit("aria-live", live.as_aria_str());
        }
        if let Some(orient) = a11y.orientation() {
            emit("aria-orientation", orient.as_aria_str());
        }
        if let Some(ac) = a11y.autocomplete() {
            emit("aria-autocomplete", ac.as_aria_str());
        }
        if let Some(hp) = a11y.has_popup() {
            emit("aria-haspopup", hp.as_aria_str());
        }
        if let Some(checked) = a11y.checked() {
            emit("aria-checked", checked.as_aria_str());
        }
        if let Some(selected) = a11y.selected() {
            emit("aria-selected", selected.as_aria_str());
        }
        if let Some(expanded) = a11y.expanded() {
            emit("aria-expanded", expanded.as_aria_str());
        }
        if let Some(pressed) = a11y.pressed() {
            emit("aria-pressed", pressed.as_aria_str());
        }
        if a11y.hidden() {
            emit("aria-hidden", "true");
        }
        if a11y.invalid() {
            emit("aria-invalid", "true");
        }
        if a11y.multiselectable() {
            emit("aria-multiselectable", "true");
        }
        if a11y.busy() {
            emit("aria-busy", "true");
        }
        let label = a11y.label();
        if !label.is_empty() {
            emit("aria-label", label);
        }
        let hint = a11y.hint();
        if !hint.is_empty() {
            emit("aria-description", hint);
        }
        let value_text = a11y.value_text();
        if !value_text.is_empty() {
            emit("aria-valuetext", value_text);
        }
        for (attr, val) in [
            ("aria-valuenow", a11y.value_now()),
            ("aria-valuemin", a11y.value_min()),
            ("aria-valuemax", a11y.value_max()),
        ] {
            if let Some(v) = val.filter(|v| v.is_finite()) {
                emit(attr, format_f64(&mut num_buf, f64::from(v)));
            }
        }
        let rel_res = a11y.relations();
        if !rel_res.is_none()
            && let Some(rel) = store.resource::<AriaRelations>(rel_res)
        {
            for (attr, val) in [
                ("aria-controls", rel.controls()),
                ("aria-labelledby", rel.labelled_by()),
                ("aria-describedby", rel.described_by()),
                ("aria-activedescendant", rel.active_descendant()),
            ] {
                if !val.is_empty() {
                    let scoped = crate::document_host::scope::scope_idref_list(id_scope, val);
                    emit(attr, &scoped);
                }
            }
        }
    }

    if let Some(ts) = store.try_row::<TableSemantics>(id) {
        ts.visit_aria_attrs(emit);
    }
}

/// Returns `true` when stale core ARIA/interaction attribute `attr` may be removed from a live
/// DOM element (`false` while a registered `WebTableSystem` owns `attr` in `plugin_attrs`).
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn should_remove_core_attr(attr: &str, plugin_attrs: &[(String, String)]) -> bool {
    !plugin_attrs.iter().any(|(k, _)| k == attr)
}

/// Synchronizes all WAI-ARIA attributes on a live `wasm32` DOM element, setting every active
/// attribute via [`visit_aria_attrs_scoped`] and removing stale attributes not owned by plugins.
///
/// Only probes [`ALL_TABLE_SEMANTICS_ATTRS`] when `sync_table_attrs` is `true` so non-table
/// nodes pay zero extra JS/DOM `hasAttribute` crossings.
#[cfg(target_arch = "wasm32")]
pub(crate) fn sync_accessibility_dom_attrs(
    store: &NodeStore,
    id: NodeId,
    el: &web_sys::Element,
    id_scope: Option<&str>,
    plugin_attrs: &[(String, String)],
    sync_table_attrs: bool,
) {
    let mut present_mask: u64 = 0;
    let base_len = ALL_ACCESSIBILITY_ATTRS.len();
    visit_aria_attrs_scoped(store, id, id_scope, |name, val| {
        if let Some(idx) = ALL_ACCESSIBILITY_ATTRS.iter().position(|&a| a == name) {
            present_mask |= 1u64 << idx;
        } else if sync_table_attrs
            && let Some(idx) = ALL_TABLE_SEMANTICS_ATTRS.iter().position(|&a| a == name)
        {
            present_mask |= 1u64 << (base_len + idx);
        }
        if el.get_attribute(name).as_deref() != Some(val) {
            let _ = el.set_attribute(name, val);
        }
    });
    for (idx, &attr) in ALL_ACCESSIBILITY_ATTRS.iter().enumerate() {
        if (present_mask & (1u64 << idx)) == 0
            && el.has_attribute(attr)
            && should_remove_core_attr(attr, plugin_attrs)
        {
            let _ = el.remove_attribute(attr);
        }
    }
    if sync_table_attrs {
        for (idx, &attr) in ALL_TABLE_SEMANTICS_ATTRS.iter().enumerate() {
            if (present_mask & (1u64 << (base_len + idx))) == 0
                && el.has_attribute(attr)
                && should_remove_core_attr(attr, plugin_attrs)
            {
                let _ = el.remove_attribute(attr);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_core_attr_removal_preserves_plugin_owned_aria_and_interaction_attrs() {
        let plugin_attrs = vec![
            ("role".to_owned(), "switch".to_owned()),
            ("aria-checked".to_owned(), "true".to_owned()),
            ("aria-disabled".to_owned(), "true".to_owned()),
        ];
        assert!(!should_remove_core_attr("role", &plugin_attrs));
        assert!(!should_remove_core_attr("aria-checked", &plugin_attrs));
        assert!(!should_remove_core_attr("aria-disabled", &plugin_attrs));
        assert!(should_remove_core_attr("aria-label", &plugin_attrs));
        assert!(should_remove_core_attr("aria-expanded", &plugin_attrs));
        assert!(should_remove_core_attr("role", &[]));
    }
}
