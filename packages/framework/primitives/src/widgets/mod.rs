//! Unstyled, accessible, compound Radix/Base-UI-style primitive namespaces.

#[cfg(feature = "button")]
pub mod accordion;
#[cfg(feature = "checkbox")]
pub mod checkbox;
pub mod choice_group;
#[cfg(feature = "button")]
pub mod collapsible;
pub mod command_palette;
pub mod data_table;
#[cfg(feature = "button")]
pub mod dialog;
pub mod emoji_picker;
pub mod forms;
pub mod glide;
#[cfg(feature = "overlays")]
pub mod hover_card;
#[cfg(feature = "button")]
pub mod menu;
pub mod overlays;
#[cfg(feature = "button")]
pub mod popover;
#[cfg(feature = "button")]
pub mod radio_group;
pub mod rotary_dial;
#[cfg(feature = "button")]
pub mod select;
pub mod selection_area;
#[cfg(feature = "button")]
pub mod sheet;
pub mod sidebar;
pub mod slider;
pub mod swipe_reveal;
#[cfg(feature = "button")]
pub mod switch;
#[cfg(feature = "button")]
pub mod tabs;
#[cfg(feature = "overlays")]
pub mod tooltip;
pub mod wizard;

/// Decodes a finite `f64` from a custom event payload (either 8-byte little-endian IEEE 754 or
/// trimmed ASCII decimal text).
#[inline]
pub(crate) fn parse_custom_f64(ev: &nativeview_store::ValidatedEvent<'_>) -> Option<f64> {
    let raw = ev.custom_data();
    if raw.len() == 8 {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(raw);
        let v = f64::from_le_bytes(bytes);
        if v.is_finite() {
            return Some(v);
        }
    }
    core::str::from_utf8(raw)
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

/// Builds a headless slot [`nativeview_view::Node`] with `data-slot`, `class`, optional reactive
/// `nv_style`, and `with` modifiers.
pub(crate) fn styled_slot_node(
    slot: &'static str,
    class: nativeview_view::Prop<nativeview_style::StyleSpec>,
    nv_style: nativeview_view::OptProp<nativeview_style::TypedStyle>,
    with: nativeview_view::ModifierList,
) -> nativeview_view::Node {
    let nv_copy = nv_style.into_copy();
    let mut node = nativeview_view::Node::new()
        .data_slot(slot)
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || nativeview_reactive::untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}

/// Builds a reactive HTML5 `data-*` attribute modifier (`HtmlDataAttrs`) when `feature = "web-html"`
/// is enabled, or a zero-cost empty [`nativeview_view::ModifierList`] otherwise.
#[cfg(feature = "web-html")]
pub fn html_data_attrs_mod(
    pairs: impl Fn() -> Vec<(String, String)> + 'static,
) -> nativeview_view::ModifierList {
    use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
    nativeview_view::ModifierList::new().with(nativeview_view::table_effect(
        nativeview_view::Prop::Derived(Box::new(pairs)),
        |tx, node, entries: &Vec<(String, String)>| {
            if entries.is_empty() {
                if tx.store().has::<HtmlDataAttrs>(node) {
                    tx.detach::<HtmlDataAttrs>(node);
                }
            } else {
                let list = DataAttrList::from_pairs(entries.clone());
                tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
            }
        },
    ))
}

/// No-op `data-*` attribute modifier when `feature = "web-html"` is disabled.
#[cfg(not(feature = "web-html"))]
#[inline]
pub fn html_data_attrs_mod(
    _pairs: impl Fn() -> Vec<(String, String)> + 'static,
) -> nativeview_view::ModifierList {
    nativeview_view::ModifierList::new()
}

/// Shared disclosure/popup trigger builder used by `collapsible::Trigger` and `select::Trigger`.
#[cfg(feature = "button")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn disclosure_trigger(
    slot: &'static str,
    role: Option<nativeview_tables::tables::AriaRole>,
    haspopup: Option<nativeview_tables::tables::AriaHasPopup>,
    disabled: nativeview_view::Prop<bool>,
    parent_disabled: Option<nativeview_reactive::CopyProp<bool>>,
    open: Option<nativeview_view::ControlledSignal<bool>>,
    content_id: Option<String>,
    on_press: Option<nativeview_reactive::Callback<()>>,
    test_id: nativeview_view::OptTextProp,
    accessibility_label: nativeview_view::OptTextProp,
    class: nativeview_view::Prop<nativeview_style::StyleSpec>,
    nv_style: nativeview_view::OptProp<nativeview_style::TypedStyle>,
    with: nativeview_view::ModifierList,
    children: nativeview_view::AnyView,
) -> impl nativeview_view::View {
    use std::borrow::Cow;
    use nativeview_tables::tables::AriaTriState;
    use nativeview_view::{OptProp, OptTextProp, Prop};

    let dis_prop = disabled.into_copy();
    let effective_disabled = Prop::Derived(Box::new(move || {
        dis_prop.get() || parent_disabled.is_some_and(|d| d.get())
    }));
    let expanded = open.map(|s| {
        OptProp::Derived(Box::new(move || {
            Some(if s.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });
    let controls = content_id
        .map(|cid| OptTextProp::Static(Some(Cow::Owned(cid))))
        .unwrap_or_default();

    let mut b = crate::pressable::Pressable::builder()
        .disabled(effective_disabled)
        .test_id(test_id)
        .data_slot(slot)
        .accessibility_label(accessibility_label)
        .aria_controls(controls)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(r) = role {
        b = b.role(r);
    }
    if let Some(hp) = haspopup {
        b = b.aria_haspopup(hp);
    }
    if let Some(exp) = expanded {
        b = b.aria_expanded(exp);
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}
