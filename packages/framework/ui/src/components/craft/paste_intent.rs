//! Rich URL preview card ([`PasteUrlPreviewCard`]) paired with
//! [`nativeview_primitives::craft::PasteWithIntentHandle`] offering one-click Undo back to the
//! exact raw pasted URL text.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_primitives::craft::{ControlCursorRole, detect_pasted_url, use_cursor_policy};
use nativeview_primitives::is_activation_key;
use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{
    AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View,
    component,
};

use crate::components::interactive::InteractionProps;
use crate::theme::{FontStack, use_theme};

/// Rich preview card for a pasted URL with an inline one-step Undo control reverting the paste
/// back to raw URL text.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn PasteUrlPreviewCard(
    /// Original raw pasted URL string.
    url: TextProp,
    /// Optional human-friendly page title (falls back to host when unset).
    #[prop(default)]
    title: OptTextProp,
    /// Optional short page summary or metadata line.
    #[prop(default)]
    description: OptTextProp,
    /// Label for the one-step revert button (default `"Paste as URL"`).
    #[prop(default)]
    revert_label: OptTextProp,
    /// Callback invoked with the exact raw URL text when the user reverts to plain text.
    #[prop(optional, strip_option, into)]
    on_revert: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let url = url.into_copy();
    let title = title.into_copy();
    let description = description.into_copy();
    let revert_label = revert_label.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let resolved_title = TextProp::Derived(Box::new(move || {
        if let Some(t) = title.get()
            && !t.trim().is_empty()
        {
            return t;
        }
        let raw = url.get();
        match detect_pasted_url(&raw) {
            Some(u) => Cow::Owned(u.host.to_owned()),
            None => raw,
        }
    }));

    let host_line = TextProp::Derived(Box::new(move || {
        let raw = url.get();
        match detect_pasted_url(&raw) {
            Some(u) if !u.path.is_empty() => Cow::Owned(format!("{}{}", u.host, u.path)),
            Some(u) => Cow::Owned(u.host.to_owned()),
            None => raw,
        }
    }));

    let has_desc = Prop::Derived(Box::new(move || {
        description.get().is_some_and(|d| !d.trim().is_empty())
    }));

    let undo_text = TextProp::Derived(Box::new(move || {
        revert_label.get().unwrap_or(Cow::Borrowed("Paste as URL"))
    }));

    let a11y_label = OptTextProp::Derived(Box::new(move || {
        Some(Cow::Owned(format!("Link preview for {}", url.get())))
    }));

    let trigger_revert = move || {
        if let Some(cb) = on_revert {
            let _ = cb.try_call(url.get().into_owned());
        }
    };

    Node::new()
        .test_id(test_id)
        .data_slot("paste-url-preview-card")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .live(AriaLive::Polite)
                .label(a11y_label),
        )
        .class(class)
        .style(move || {
            let theme = use_theme();
            TypedStyle::row()
                .align(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(theme.spacing.md)
                .padding_xy(theme.spacing.md, theme.spacing.sm)
                .radius(theme.radius.md)
                .bg(theme.surface.raised)
                .border(1.0, theme.border.default)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(
            Node::new()
                .data_slot("paste-url-preview-meta")
                .style(TypedStyle::col().gap(2.0).flex_1().min_width_px(0.0))
                .child(
                    Text(resolved_title)
                        .data_slot("paste-url-preview-title")
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .font_weight(600)
                                .color(theme.text.primary)
                        }),
                )
                .child(Show::new(has_desc, move || {
                    Text(TextProp::Derived(Box::new(move || {
                        description.get().unwrap_or(Cow::Borrowed(""))
                    })))
                    .data_slot("paste-url-preview-description")
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.label.size)
                            .color(theme.text.secondary)
                    })
                }))
                .child(
                    Text(host_line)
                        .data_slot("paste-url-preview-url")
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_family(FontStack::Mono.css())
                                .font_size(theme.typography.caption.size)
                                .color(theme.text.tertiary)
                        }),
                ),
        )
        .child(
            Node::new()
                .data_slot("paste-url-preview-undo")
                .with(InteractionProps::new().focusable(true).tab_index(Some(0)))
                .aria(AriaProps::new().role(AriaRole::Button))
                .style(move || {
                    let theme = use_theme();
                    let cursor = use_cursor_policy().resolve(ControlCursorRole::InPlaceControl);
                    let focus_ring = theme.border.focus;
                    TypedStyle::row()
                        .align(FlexAlign::Center)
                        .flex_shrink(0.0)
                        .padding_xy(10.0, 5.0)
                        .radius(theme.radius.sm)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.subtle)
                        .color(theme.text.secondary)
                        .font_size(theme.typography.caption.size)
                        .font_weight(600)
                        .cursor(cursor)
                        .on_focus_visible_with(|p| p.outline(2.0, focus_ring).outline_offset(2.0))
                })
                .on_press(move |_| trigger_revert())
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        trigger_revert();
                    }
                })
                .child(Text(undo_text)),
        )
}
