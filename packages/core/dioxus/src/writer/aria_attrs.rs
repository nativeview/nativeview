//! WAI-ARIA attribute parsing and clearing for [`super::StoreMutationTx`].
//!
//! Extracted from `attributes.rs` to keep every writer module compact (`<= 450` lines) while
//! guaranteeing every `Accessibility` column has symmetric set and `AttributeValue::None` clear
//! handling.

use nativeview_store::NodeId;
use nativeview_tables::tables::{
    Accessibility, AriaAutoComplete, AriaHasPopup, AriaLive, AriaOrientation, AriaRelations,
    AriaRole, AriaTriState,
};

use super::attributes_num::apply_numeric_attr_untracked;
use super::StoreMutationTx;

impl StoreMutationTx<'_, '_> {
    #[inline]
    pub(super) fn apply_aria_int_attr(&mut self, node: NodeId, name: &str, v: i64) -> bool {
        match name {
            "aria-level" | "ariaLevel" | "aria_level" => {
                let lvl = (v > 0).then(|| v.min(i64::from(u8::MAX)) as u8);
                self.tx.edit::<Accessibility>(node).level(lvl);
                true
            }
            _ => false,
        }
    }

    #[inline]
    pub(super) fn apply_aria_bool_attr(&mut self, node: NodeId, name: &str, b: bool) -> bool {
        match name {
            "ariaChecked" | "aria-checked" | "aria_checked" => {
                self.tx.edit::<Accessibility>(node).checked(Some(if b {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                }));
            }
            "ariaSelected" | "aria-selected" | "aria_selected" => {
                self.tx.edit::<Accessibility>(node).selected(Some(if b {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                }));
            }
            "ariaExpanded" | "aria-expanded" | "aria_expanded" => {
                self.tx.edit::<Accessibility>(node).expanded(Some(if b {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                }));
            }
            "ariaPressed" | "aria-pressed" | "aria_pressed" => {
                self.tx.edit::<Accessibility>(node).pressed(Some(if b {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                }));
            }
            "ariaHasPopup" | "aria-haspopup" | "aria_haspopup" => {
                self.tx.edit::<Accessibility>(node).has_popup(Some(if b {
                    AriaHasPopup::True
                } else {
                    AriaHasPopup::None
                }));
            }
            "ariaHidden" | "aria-hidden" | "aria_hidden" => {
                self.tx.edit::<Accessibility>(node).hidden(b);
            }
            "ariaBusy" | "aria-busy" | "aria_busy" => {
                self.tx.edit::<Accessibility>(node).busy(b);
            }
            "ariaModal" | "aria-modal" | "aria_modal" => {
                self.tx.edit::<Accessibility>(node).modal(b);
            }
            "ariaInvalid" | "aria-invalid" | "aria_invalid" => {
                self.tx.edit::<Accessibility>(node).invalid(b);
            }
            "ariaMultiSelectable" | "aria-multiselectable" | "aria_multiselectable" => {
                self.tx.edit::<Accessibility>(node).multiselectable(b);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn apply_aria_str_attr(&mut self, node: NodeId, name: &str, value: &str) -> bool {
        match name {
            "accessibilityLabel" | "aria-label" | "ariaLabel" => {
                self.tx.edit::<Accessibility>(node).label(value);
            }
            "accessibilityHint" => {
                self.tx.edit::<Accessibility>(node).hint(value);
            }
            "accessibilityRole" | "role" => {
                let role = AriaRole::parse(value);
                self.tx.edit::<Accessibility>(node).role(role);
            }
            "aria-level" | "ariaLevel" | "aria_level" => {
                if let Ok(lvl) = value.trim().parse::<u8>() {
                    self.tx
                        .edit::<Accessibility>(node)
                        .level((lvl > 0).then_some(lvl));
                }
            }
            "ariaChecked" | "aria-checked" | "aria_checked" => {
                self.tx
                    .edit::<Accessibility>(node)
                    .checked(parse_tri_state(value));
            }
            "ariaSelected" | "aria-selected" | "aria_selected" => {
                self.tx
                    .edit::<Accessibility>(node)
                    .selected(parse_tri_state(value));
            }
            "ariaExpanded" | "aria-expanded" | "aria_expanded" => {
                self.tx
                    .edit::<Accessibility>(node)
                    .expanded(parse_tri_state(value));
            }
            "ariaPressed" | "aria-pressed" | "aria_pressed" => {
                self.tx
                    .edit::<Accessibility>(node)
                    .pressed(parse_tri_state(value));
            }
            "ariaHasPopup" | "aria-haspopup" | "aria_haspopup" => {
                self.tx
                    .edit::<Accessibility>(node)
                    .has_popup(AriaHasPopup::parse(value));
            }
            "ariaValueText" | "aria-valuetext" | "aria_valuetext" => {
                self.tx.edit::<Accessibility>(node).value_text(value);
            }
            "ariaLive" | "aria-live" | "aria_live" => {
                let live = match value.trim() {
                    "polite" => Some(AriaLive::Polite),
                    "assertive" => Some(AriaLive::Assertive),
                    "off" => Some(AriaLive::Off),
                    _ => None,
                };
                self.tx.edit::<Accessibility>(node).live(live);
            }
            "ariaOrientation" | "aria-orientation" | "aria_orientation" => {
                let orient = match value.trim() {
                    "horizontal" => Some(AriaOrientation::Horizontal),
                    "vertical" => Some(AriaOrientation::Vertical),
                    _ => None,
                };
                self.tx.edit::<Accessibility>(node).orientation(orient);
            }
            "ariaAutoComplete" | "aria-autocomplete" | "aria_autocomplete" => {
                let ac = match value.trim() {
                    "inline" => Some(AriaAutoComplete::Inline),
                    "list" | "both" => Some(AriaAutoComplete::List),
                    "none" => Some(AriaAutoComplete::None),
                    _ => None,
                };
                self.tx.edit::<Accessibility>(node).autocomplete(ac);
            }
            "ariaControls" | "aria-controls" | "aria_controls" | "ariaLabelledBy"
            | "aria-labelledby" | "aria_labelledby" | "ariaDescribedBy" | "aria-describedby"
            | "aria_describedby" | "ariaActiveDescendant" | "aria-activedescendant"
            | "aria_activedescendant" => self.set_aria_relation(node, name, value),
            "ariaModal" | "aria-modal" | "aria_modal" | "ariaInvalid" | "aria-invalid"
            | "aria_invalid" | "ariaMultiSelectable" | "aria-multiselectable"
            | "aria_multiselectable" | "ariaHidden" | "aria-hidden" | "aria_hidden"
            | "ariaBusy" | "aria-busy" | "aria_busy" => {
                let b = matches!(value.trim(), "true" | "1");
                let _ = self.apply_aria_bool_attr(node, name, b);
            }
            "ariaValueNow" | "aria-valuenow" | "aria_valuenow" | "ariaValueMin"
            | "aria-valuemin" | "aria_valuemin" | "ariaValueMax" | "aria-valuemax"
            | "aria_valuemax" => {
                if let Ok(v) = value.trim().parse::<f64>() {
                    let _ = apply_numeric_attr_untracked(self.tx, node, name, v);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn clear_aria_attr(&mut self, node: NodeId, name: &str) -> bool {
        let has_row = self.tx.store().has::<Accessibility>(node);
        match name {
            "accessibilityLabel" | "aria-label" | "ariaLabel" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).label("");
                }
            }
            "accessibilityHint" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).hint("");
                }
            }
            "accessibilityRole" | "role" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).role(None);
                }
            }
            "aria-level" | "ariaLevel" | "aria_level" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).level(None);
                }
            }
            "ariaModal" | "aria-modal" | "aria_modal" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).modal(false);
                }
            }
            "ariaLive" | "aria-live" | "aria_live" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).live(None);
                }
            }
            "ariaOrientation" | "aria-orientation" | "aria_orientation" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).orientation(None);
                }
            }
            "ariaAutoComplete" | "aria-autocomplete" | "aria_autocomplete" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).autocomplete(None);
                }
            }
            "ariaHasPopup" | "aria-haspopup" | "aria_haspopup" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).has_popup(None);
                }
            }
            "ariaChecked" | "aria-checked" | "aria_checked" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).checked(None);
                }
            }
            "ariaSelected" | "aria-selected" | "aria_selected" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).selected(None);
                }
            }
            "ariaExpanded" | "aria-expanded" | "aria_expanded" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).expanded(None);
                }
            }
            "ariaPressed" | "aria-pressed" | "aria_pressed" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).pressed(None);
                }
            }
            "ariaHidden" | "aria-hidden" | "aria_hidden" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).hidden(false);
                }
            }
            "ariaInvalid" | "aria-invalid" | "aria_invalid" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).invalid(false);
                }
            }
            "ariaMultiSelectable" | "aria-multiselectable" | "aria_multiselectable" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).multiselectable(false);
                }
            }
            "ariaBusy" | "aria-busy" | "aria_busy" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).busy(false);
                }
            }
            "ariaValueText" | "aria-valuetext" | "aria_valuetext" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).value_text("");
                }
            }
            "ariaValueNow" | "aria-valuenow" | "aria_valuenow" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).value_now(None);
                }
            }
            "ariaValueMin" | "aria-valuemin" | "aria_valuemin" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).value_min(None);
                }
            }
            "ariaValueMax" | "aria-valuemax" | "aria_valuemax" => {
                if has_row {
                    self.tx.edit::<Accessibility>(node).value_max(None);
                }
            }
            "ariaControls" | "aria-controls" | "aria_controls" | "ariaLabelledBy"
            | "aria-labelledby" | "aria_labelledby" | "ariaDescribedBy" | "aria-describedby"
            | "aria_describedby" | "ariaActiveDescendant" | "aria-activedescendant"
            | "aria_activedescendant" => {
                if has_row {
                    self.set_aria_relation(node, name, "");
                }
            }
            _ => return false,
        }
        true
    }

    fn set_aria_relation(&mut self, node: NodeId, name: &str, value: &str) {
        if value.is_empty() && !self.tx.store().has::<Accessibility>(node) {
            return;
        }
        let mut rel = self
            .tx
            .store()
            .try_row::<Accessibility>(node)
            .and_then(|a| {
                let r = a.relations();
                (!r.is_none())
                    .then(|| self.tx.store().resource::<AriaRelations>(r).map(|v| v.to_owned()))
                    .flatten()
            })
            .unwrap_or_default();
        match name {
            "ariaControls" | "aria-controls" | "aria_controls" => rel.controls = value.to_owned(),
            "ariaLabelledBy" | "aria-labelledby" | "aria_labelledby" => {
                rel.labelled_by = value.to_owned();
            }
            "ariaDescribedBy" | "aria-describedby" | "aria_describedby" => {
                rel.described_by = value.to_owned();
            }
            _ => rel.active_descendant = value.to_owned(),
        }
        let next = (!rel.controls.is_empty()
            || !rel.labelled_by.is_empty()
            || !rel.described_by.is_empty()
            || !rel.active_descendant.is_empty())
            .then_some(rel);
        self.tx.edit::<Accessibility>(node).relations(next.as_ref());
    }
}

#[inline]
fn parse_tri_state(s: &str) -> Option<AriaTriState> {
    match s.trim() {
        "true" => Some(AriaTriState::True),
        "false" => Some(AriaTriState::False),
        "mixed" => Some(AriaTriState::Mixed),
        _ => None,
    }
}
