//! From the row of a field to its live element.

use nativeview_abi::NodeId;
use nativeview_store::NodeStore;
use nativeview_text_input::TextInputRef;

use super::events::lock;
use super::{Rules, spans_of};
use crate::TextInputWebSystem;

impl TextInputWebSystem {
    /// Takes `el` as the element of a rich field; `true` when it is new.
    pub(crate) fn mount_rich(
        &self,
        store: &NodeStore,
        node: NodeId,
        ti: TextInputRef<'_>,
        el: &web_sys::Element,
    ) -> bool {
        let mut fields = lock(&self.rich_fields);
        let fresh = fields.get(node).is_none_or(|f| f.element() != el);
        fields.mount(node, el).rules = Rules::of(ti, crate::is_disabled(store, node));
        fresh
    }

    /// Shows the row's text and spans; its spans alone when the field already shows its text.
    pub(crate) fn show_rich(
        &self,
        store: &NodeStore,
        node: NodeId,
        ti: TextInputRef<'_>,
        write: bool,
        composing: bool,
    ) -> bool {
        let mut fields = lock(&self.rich_fields);
        let Some(field) = fields.get_mut(node) else {
            return false;
        };
        let differs = field.shown() != ti.value();
        if composing {
            field.show_later(spans_of(store, ti));
        } else if write || !differs {
            field.show(ti.value(), spans_of(store, ti));
        }
        write && differs && !composing
    }
}
