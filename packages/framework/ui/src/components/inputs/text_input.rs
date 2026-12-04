//! Cross-platform text input primitive ([`TextInput`]) writing the standalone `nv.text_input`
//! capability table (`nativeview-text-input`) via [`table_attr`] and routing typed [`TextInputEvent`]s
//! through `ontableevent`.

use std::any::Any;

use dioxus_core::{Attribute, EventHandler};
use dioxus_core_macro::Props;
use nativeview_abi::{EventSet, NodeId};
use nativeview_dioxus::dioxus_elements::events as nv_events;
use nativeview_dioxus::prelude::*;
use nativeview_store::Transaction;
use nativeview_tables::tables::{CursorKind, Display, Interaction};
pub use nativeview_text_input::{
    AutofillHint, InputKind, InputMode, TextInput as TextInputTable, TextInputEvent, TextInputRow,
};

#[derive(PartialEq, Eq)]
struct TextInputInteraction {
    focusable: bool,
    captures_text_keys: bool,
}

impl TableWriter for TextInputInteraction {
    fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        tx.edit::<Interaction>(node)
            .focusable(self.focusable)
            .captures_text_keys(self.captures_text_keys);
    }

    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
        if tx.store().has::<Interaction>(node) {
            tx.edit::<Interaction>(node)
                .focusable(false)
                .captures_text_keys(false);
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased Dioxus attribute diff: one downcast per changed `nv_table` attribute, after TypeIds matched"
    )]
    fn writes_same(&self, other: &dyn TableWriter) -> bool {
        (other as &dyn Any)
            .downcast_ref::<Self>()
            .is_some_and(|o| o == self)
    }
}

/// Low-level cross-platform editable text input emitting `nv.text_input` (`nativeview-text-input`) with
/// zero extra wrapper nodes.
///
/// Use [`crate::Input`] for a themed form field with label/helper/error chrome, or [`TextInput`]
/// directly for custom-styled search boxes, combobox inputs, command palettes, and hidden form
/// fields (`input_kind: InputKind::Hidden`).
#[component]
pub fn TextInput(
    #[props(default)] value: String,
    #[props(default)] value_gen: u32,
    #[props(default)] placeholder: Option<String>,
    #[props(default)] pattern: Option<String>,
    #[props(default)] multiline: bool,
    #[props(default)] secure: bool,
    #[props(default)] read_only: bool,
    #[props(default)] required: bool,
    #[props(default)] disabled: bool,
    #[props(default)] input_kind: Option<InputKind>,
    #[props(default)] input_type: Option<String>,
    #[props(default)] input_mode: Option<InputMode>,
    #[props(default)] autocomplete: Option<AutofillHint>,
    #[props(default)] min_length: Option<u16>,
    #[props(default)] max_length: Option<u16>,
    #[props(default)] autofocus: bool,
    #[props(default)] tab_index: Option<i16>,
    #[props(default)] id: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] accessibility_role: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] aria_labelledby: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] aria_invalid: Option<String>,
    #[props(default)] aria_haspopup: Option<String>,
    #[props(default)] aria_expanded: Option<String>,
    #[props(default)] aria_controls: Option<String>,
    #[props(default)] aria_autocomplete: Option<String>,
    #[props(default)] aria_activedescendant: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
    #[props(default)] on_change: Option<EventHandler<String>>,
    #[props(default)] on_submit: Option<EventHandler<String>>,
    #[props(default)] on_composition_start: Option<EventHandler<String>>,
    #[props(default)] on_composition_update: Option<EventHandler<String>>,
    #[props(default)] on_composition_end: Option<EventHandler<String>>,
    #[props(default)] on_focus: Option<EventHandler<FocusEvent>>,
    #[props(default)] on_blur: Option<EventHandler<FocusEvent>>,
    #[props(default)] on_key_down: Option<EventHandler<KeyEvent>>,
    #[props(default)] on_pointer_down: Option<EventHandler<PointerEvent>>,
    #[props(default)] on_pointer_up: Option<EventHandler<PointerEvent>>,
    #[props(default)] on_pointer_cancel: Option<EventHandler<PointerEvent>>,
    #[props(default)] on_press: Option<EventHandler<PressEvent>>,
) -> Element {
    let resolved_kind = input_kind
        .or_else(|| input_type.as_deref().and_then(InputKind::parse))
        .unwrap_or(InputKind::Text);
    let is_hidden = resolved_kind == InputKind::Hidden;
    let effective_secure = secure || resolved_kind == InputKind::Password;

    let row = TextInputRow {
        value,
        placeholder: placeholder.unwrap_or_default(),
        pattern: pattern.unwrap_or_default(),
        multiline,
        secure: effective_secure,
        read_only,
        required,
        input_kind: resolved_kind,
        input_mode: input_mode.unwrap_or_default(),
        autofill: autocomplete,
        min_length,
        max_length,
        value_gen,
    };
    let text_input_table = table_attr::<TextInputTable, _>(row, TextInputRow::write);

    let mut ev_bits: u32 = 0;
    if on_change.is_some() {
        ev_bits |= TextInputEvent::Change.bit();
    }
    if on_submit.is_some() {
        ev_bits |= TextInputEvent::Submit.bit();
    }
    if on_composition_start.is_some() {
        ev_bits |= TextInputEvent::CompositionStart.bit();
    }
    if on_composition_update.is_some() {
        ev_bits |= TextInputEvent::CompositionUpdate.bit();
    }
    if on_composition_end.is_some() {
        ev_bits |= TextInputEvent::CompositionEnd.bit();
    }
    let listener_table = (ev_bits != 0)
        .then(|| table_listener_attr::<TextInputTable>(EventSet::from_raw(ev_bits)));

    let interaction_table = (!is_hidden).then(|| {
        TableAttr::new(TextInputInteraction {
            focusable: !disabled,
            captures_text_keys: true,
        })
    });
    let merged_table = TableAttr::chain_all([
        Some(text_input_table),
        listener_table,
        interaction_table,
        nv_table,
    ]);

    let resolved_style = if is_hidden {
        TypedStyle::new()
            .merge_opt(nv_style.as_ref())
            .display(Display::None)
    } else {
        TypedStyle::new()
            .cursor(CursorKind::Text)
            .merge_opt(nv_style.as_ref())
    };

    let resolved_role = if is_hidden {
        None
    } else {
        Some(accessibility_role.unwrap_or_else(|| {
            if resolved_kind == InputKind::Search {
                "searchbox".to_owned()
            } else {
                "textbox".to_owned()
            }
        }))
    };
    let resolved_tab_index = if is_hidden {
        None
    } else {
        Some(i64::from(tab_index.unwrap_or(if disabled { -1 } else { 0 })))
    };

    let mut listeners: Vec<Attribute> = Vec::new();
    if ev_bits != 0 {
        listeners.push(nv_events::ontableevent(move |ev: TableEvent| {
            let data = ev.data();
            if data.table_key != TextInputTable::KEY {
                return;
            }
            let Some(kind) = TextInputEvent::from_event_id(data.event_id) else {
                return;
            };
            let text = data.text().unwrap_or("").to_owned();
            match kind {
                TextInputEvent::Change => {
                    if let Some(h) = on_change {
                        h.call(text);
                    }
                }
                TextInputEvent::Submit => {
                    if let Some(h) = on_submit {
                        h.call(text);
                    }
                }
                TextInputEvent::CompositionStart => {
                    if let Some(h) = on_composition_start {
                        h.call(text);
                    }
                }
                TextInputEvent::CompositionUpdate => {
                    if let Some(h) = on_composition_update {
                        h.call(text);
                    }
                }
                TextInputEvent::CompositionEnd => {
                    if let Some(h) = on_composition_end {
                        h.call(text);
                    }
                }
            }
        }));
    }
    if let Some(h) = on_focus {
        listeners.push(nv_events::onfocus(move |ev: FocusEvent| h.call(ev)));
    }
    if let Some(h) = on_blur {
        listeners.push(nv_events::onblur(move |ev: FocusEvent| h.call(ev)));
    }
    if let Some(h) = on_key_down {
        listeners.push(nv_events::onkeydown(move |ev: KeyEvent| h.call(ev)));
    }
    if let Some(h) = on_pointer_down {
        listeners.push(nv_events::onpointerdown(move |ev: PointerEvent| h.call(ev)));
    }
    if let Some(h) = on_pointer_up {
        listeners.push(nv_events::onpointerup(move |ev: PointerEvent| h.call(ev)));
    }
    if let Some(h) = on_pointer_cancel {
        listeners.push(nv_events::onpointercancel(move |ev: PointerEvent| h.call(ev)));
    }
    if let Some(h) = on_press {
        listeners.push(nv_events::onpress(move |ev: PressEvent| h.call(ev)));
    }

    rsx! {
        view {
            id: id,
            test_id: test_id,
            nv_table: merged_table,
            disabled: disabled,
            autofocus: !is_hidden && autofocus,
            tab_index: resolved_tab_index,
            accessibility_role: resolved_role,
            accessibility_label: accessibility_label,
            aria_labelledby: aria_labelledby,
            aria_describedby: aria_describedby,
            aria_invalid: aria_invalid,
            aria_haspopup: aria_haspopup,
            aria_expanded: aria_expanded,
            aria_controls: aria_controls,
            aria_autocomplete: aria_autocomplete,
            aria_activedescendant: aria_activedescendant,
            nv_style: resolved_style,
            ..listeners,
        }
    }
}
