//! Direct `DragDrop` sparse-table attribute application (`draggable`, `dropAccept`,
//! `dropEffect`, `dragMime`, `dragData`) on [`StoreMutationTx`].

use dioxus_core::{AnyValue, AttributeValue, IntoAttributeValue};
use nativeview_store::NodeId;
use nativeview_tables::tables::{DragAcceptMask, DragDrop, DropEffect};
use std::rc::Rc;

use super::StoreMutationTx;

/// Typed `IntoAttributeValue` wrapper carrying [`DragAcceptMask`] into RSX `drop_accept`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DropAccept(pub DragAcceptMask);

impl From<DragAcceptMask> for DropAccept {
    #[inline]
    fn from(mask: DragAcceptMask) -> Self {
        Self(mask)
    }
}

impl IntoAttributeValue for DropAccept {
    #[inline]
    fn into_value(self) -> AttributeValue {
        AttributeValue::Any(Rc::new(self.0))
    }
}

/// Typed `IntoAttributeValue` wrapper carrying [`DropEffect`] into RSX `drop_effect`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DropEffectAttr(pub DropEffect);

impl From<DropEffect> for DropEffectAttr {
    #[inline]
    fn from(effect: DropEffect) -> Self {
        Self(effect)
    }
}

impl IntoAttributeValue for DropEffectAttr {
    #[inline]
    fn into_value(self) -> AttributeValue {
        AttributeValue::Any(Rc::new(self.0))
    }
}

impl StoreMutationTx<'_, '_> {
    #[expect(
        clippy::disallowed_methods,
        reason = "Dioxus AttributeValue::Any boundary unpacks typed drag RSX attributes"
    )]
    pub(super) fn apply_drag_any_attr(
        &mut self,
        node: NodeId,
        name: &str,
        any: &Rc<dyn AnyValue>,
    ) -> bool {
        if matches!(name, "dropAccept" | "drop-accept" | "drop_accept")
            && let Some(&mask) = any.as_any().downcast_ref::<DragAcceptMask>()
        {
            self.tx.edit::<DragDrop>(node).accept(mask);
            return true;
        }
        if matches!(name, "dropEffect" | "drop-effect" | "drop_effect")
            && let Some(&effect) = any.as_any().downcast_ref::<DropEffect>()
        {
            self.tx.edit::<DragDrop>(node).drop_effect(effect);
            return true;
        }
        false
    }

    pub(super) fn apply_drag_bool_attr(&mut self, node: NodeId, name: &str, b: bool) -> bool {
        if name == "draggable" {
            self.tx.edit::<DragDrop>(node).draggable(b);
            return true;
        }
        false
    }

    pub(super) fn apply_drag_str_attr(&mut self, node: NodeId, name: &str, value: &str) -> bool {
        match name {
            "draggable" => {
                let b = matches!(value.trim(), "" | "true" | "1");
                self.tx.edit::<DragDrop>(node).draggable(b);
                true
            }
            "dropAccept" | "drop-accept" | "drop_accept" => {
                let mask = DragAcceptMask::parse(value);
                self.tx.edit::<DragDrop>(node).accept(mask);
                true
            }
            "dropEffect" | "drop-effect" | "drop_effect" => {
                let effect = DropEffect::parse(value).unwrap_or(DropEffect::None);
                self.tx.edit::<DragDrop>(node).drop_effect(effect);
                true
            }
            "dragMime" | "drag-mime" | "drag_mime" => {
                self.tx.edit::<DragDrop>(node).drag_mime(value);
                true
            }
            "dragData" | "drag-data" | "drag_data" => {
                self.tx.edit::<DragDrop>(node).drag_data(value);
                true
            }
            _ => false,
        }
    }

    pub(super) fn clear_drag_attr(&mut self, node: NodeId, name: &str) -> bool {
        if !self.tx.store().has::<DragDrop>(node) {
            return matches!(
                name,
                "draggable"
                    | "dropAccept"
                    | "drop-accept"
                    | "drop_accept"
                    | "dropEffect"
                    | "drop-effect"
                    | "drop_effect"
                    | "dragMime"
                    | "drag-mime"
                    | "drag_mime"
                    | "dragData"
                    | "drag-data"
                    | "drag_data"
            );
        }
        match name {
            "draggable" => {
                self.tx.edit::<DragDrop>(node).draggable(false);
                true
            }
            "dropAccept" | "drop-accept" | "drop_accept" => {
                self.tx.edit::<DragDrop>(node).accept(DragAcceptMask::EMPTY);
                true
            }
            "dropEffect" | "drop-effect" | "drop_effect" => {
                self.tx.edit::<DragDrop>(node).drop_effect(DropEffect::None);
                true
            }
            "dragMime" | "drag-mime" | "drag_mime" => {
                self.tx.edit::<DragDrop>(node).drag_mime("");
                true
            }
            "dragData" | "drag-data" | "drag_data" => {
                self.tx.edit::<DragDrop>(node).drag_data("");
                true
            }
            _ => false,
        }
    }
}
