//! Single canonical WAI-ARIA (+ `<ol start reversed>`) emitter shared identically by SSR
//! (`write_core_ssr_attrs`) and the live `wasm32` DOM (`wasm/element.rs`) so
//! server-rendered markup and hydrated/live DOM attributes can never drift.

use nativeview_abi::num::{format_f64, format_u64};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaHasPopup, AriaRelations};

/// Canonical WAI-ARIA `aria-haspopup` attribute token.
#[inline]
pub const fn aria_haspopup_str(v: AriaHasPopup) -> &'static str {
    v.as_aria_str()
}

/// Exhaustive ordered list of every HTML attribute governed by the fields of [`Accessibility`].
pub const ALL_ACCESSIBILITY_ATTRS: [&str; 33] = [
    "role", "aria-level", "aria-modal", "aria-live", "aria-orientation",
    "aria-autocomplete", "aria-haspopup", "aria-current", "aria-checked", "aria-selected",
    "aria-expanded", "aria-pressed", "aria-hidden", "aria-invalid", "aria-multiselectable",
    "aria-busy", "aria-multiline", "aria-readonly", "aria-required", "aria-label",
    "aria-description", "aria-valuetext", "aria-keyshortcuts", "aria-valuenow", "aria-valuemin",
    "aria-valuemax", "aria-controls", "aria-labelledby", "aria-describedby", "aria-activedescendant",
    "aria-owns", "start", "reversed",
];

/// Visits every present WAI-ARIA attribute for `id`'s [`Accessibility`] row (any of
/// [`ALL_ACCESSIBILITY_ATTRS`], including the 5 [`AriaRelations`] ID-ref attributes).
pub fn visit_accessibility_attrs(
    store: &NodeStore,
    id: NodeId,
    emit: impl FnMut(&'static str, &str),
) {
    visit_aria_attrs_scoped(store, id, None, emit);
}

/// Visits every present WAI-ARIA attribute for `id`, prefixing the 5 [`AriaRelations`] IDREF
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
        crate::css::list::visit_list_attrs(&a11y, &mut num_buf, &mut emit);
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
        if let Some(current) = a11y.current() {
            emit("aria-current", current.as_aria_str());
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
        if a11y.multiselectable() { emit("aria-multiselectable", "true"); }
        if a11y.busy() { emit("aria-busy", "true"); }
        if a11y.multiline() { emit("aria-multiline", "true"); }
        if a11y.read_only() { emit("aria-readonly", "true"); }
        if a11y.required() { emit("aria-required", "true"); }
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
        let key_shortcuts = a11y.key_shortcuts();
        if !key_shortcuts.is_empty() {
            emit("aria-keyshortcuts", key_shortcuts);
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
                ("aria-owns", rel.owns()),
            ] {
                if !val.is_empty() {
                    let scoped = crate::document_host::scope::scope_idref_list(id_scope, val);
                    emit(attr, &scoped);
                }
            }
        }
    }

}

/// Synchronizes all WAI-ARIA attributes on a live `wasm32` DOM element: writes each attribute
/// [`visit_aria_attrs_scoped`] emits whose value differs from what `shadow` recorded and removes
/// the previously present ones that are gone. Names a plugin owns (`plugin_attrs`) are the
/// plugin's. An unchanged attribute costs no DOM call ([INV:web-no-dom-readback]).
#[cfg(target_arch = "wasm32")]
pub(crate) fn sync_accessibility_dom_attrs(
    shadow: &mut crate::table_system::shadow::DomShadow,
    store: &NodeStore,
    id: NodeId,
    el: &web_sys::Element,
    id_scope: Option<&str>,
    plugin_attrs: &[(String, String)],
) {
    use crate::table_system::shadow::plugin_owns;
    let mut seen = 0u64;
    visit_aria_attrs_scoped(store, id, id_scope, |name, val| {
        let Some(idx) = ALL_ACCESSIBILITY_ATTRS.iter().position(|&a| a == name) else {
            debug_assert!(false, "{name} missing from ALL_ACCESSIBILITY_ATTRS");
            return;
        };
        if plugin_owns(plugin_attrs, name) {
            return;
        }
        seen |= 1 << idx;
        if shadow.aria_attr(id, idx, Some(val)) {
            let _ = el.set_attribute(name, val);
        }
    });
    let mut gone = shadow.aria_present(id) & !seen;
    while gone != 0 {
        let idx = gone.trailing_zeros() as usize;
        gone &= gone - 1;
        let attr = ALL_ACCESSIBILITY_ATTRS[idx];
        if !plugin_owns(plugin_attrs, attr) && shadow.aria_attr(id, idx, None) {
            let _ = el.remove_attribute(attr);
        }
    }
}
