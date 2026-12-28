//! Safe inline [`LinkifiedText`] splitting plain text into inline [`AttributedText`] runs and
//! clickable URL/email links with linear-time zero-regex scanning, true `role="link"` semantics,
//! explicit navigation ownership, and zero unsafe HTML.

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{Callback, ReadSignal};
use nativeview_style::{PlatformKind, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, CursorKind, TextAlign, TextDecoration};
use nativeview_view::{
    AnyView, AriaProps, For, ModifierList, OptProp, OptTextProp, Prop, Text, TextProp, View,
    component,
};

use crate::parts::{
    HAS_LINKING_FEATURE, InteractionProps, LinkifiedKind, LinkifiedSegment, is_link_activation_key,
    link_value_modifier, split_linkified_segments, try_open_external_url,
};
use crate::theme::use_theme;
use crate::{AttributedText, active_bg, hover_bg};

#[derive(Debug, Clone, PartialEq, Eq)]
struct OwnedSegment {
    idx: usize,
    text: String,
    href: Option<String>,
    kind: Option<LinkifiedKind>,
}

/// Renders `text` inside a native [`AttributedText`] paragraph, automatically turning safe
/// `https://`, `http://`, `www.`, and email spans into interactive `role="link"` spans without
/// regex backtracking or unsafe HTML injection.
///
/// Unsafe schemes (`javascript:`, `data:`, `vbscript:`, `file:`, `blob:`) are never linkified and
/// remain plain text. When `on_link_press` is provided, it owns activation cleanly on every host
/// (including Web, without `_blank` bypassing interception); otherwise safe links use native
/// `nv.link` / `open_external_url` when `feature = "linking"` is enabled, or stay inert text when
/// neither handler nor linking is available.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn LinkifiedText(
    text: TextProp,
    #[prop(optional, strip_option, into)] on_link_press: Option<Callback<String>>,
    #[prop(default = true)] linkify_emails: Prop<bool>,
    #[prop(default = true)] open_in_new_tab: Prop<bool>,
    #[prop(default)] text_align: OptProp<TextAlign>,
    #[prop(default)] font_size: OptProp<f32>,
    #[prop(default)] line_height_ratio: OptProp<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let text_copy = text.into_copy();
    let emails_copy = linkify_emails.into_copy();
    let new_tab_copy = open_in_new_tab.into_copy();

    let segments = Prop::Derived(Box::new(move || {
        let raw = text_copy.get();
        let allow_emails = emails_copy.get();
        split_linkified_segments(raw.as_ref(), allow_emails)
            .into_iter()
            .enumerate()
            .map(|(idx, seg)| match seg {
                LinkifiedSegment::Plain(s) => OwnedSegment {
                    idx,
                    text: s.to_owned(),
                    href: None,
                    kind: None,
                },
                LinkifiedSegment::Link { text, href, kind } => OwnedSegment {
                    idx,
                    text: text.to_owned(),
                    href: Some(href),
                    kind: Some(kind),
                },
            })
            .collect::<Vec<OwnedSegment>>()
    }));

    let runs = For::new(
        segments,
        |seg: &OwnedSegment| (seg.idx, seg.href.clone(), seg.text.clone()),
        move |seg_sig: ReadSignal<OwnedSegment>| {
            let seg = seg_sig.get();
            let Some(href) = seg.href else {
                return AnyView::new(Text(seg.text));
            };
            if on_link_press.is_none() && !HAS_LINKING_FEATURE {
                return AnyView::new(Text(seg.text));
            }

            let kind = seg.kind;
            // Only emit `nv.link` with `_blank` when no custom `on_link_press` owns navigation,
            // because Web `_blank` anchors resolve to `BrowserOnly` and skip `Press` listeners.
            let mods = if on_link_press.is_none() {
                let href_link = href.clone();
                link_value_modifier(
                    Prop::Derived(Box::new(move || href_link.clone())),
                    Prop::Derived(Box::new(move || {
                        new_tab_copy.get() && kind == Some(LinkifiedKind::Url)
                    })),
                )
            } else {
                ModifierList::new()
            };

            let mut link = Text(seg.text)
                .data_slot("linkified-link")
                .with(mods)
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .aria(AriaProps::new().role(AriaRole::Link))
                .style(move || {
                    let theme = use_theme();
                    let hover = hover_bg(&theme, ColorRgba::TRANSPARENT);
                    let active = active_bg(&theme, ColorRgba::TRANSPARENT);
                    let focus = theme.border.focus;
                    TypedStyle::new()
                        .color(theme.text.link)
                        .text_decoration(TextDecoration::UNDERLINE)
                        .cursor(CursorKind::Pointer)
                        .on_hover_with(|p| p.bg(hover).text_decoration(TextDecoration::UNDERLINE))
                        .on_active_with(|p| p.bg(active))
                        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(1.0))
                });

            if let Some(cb) = on_link_press {
                let href_press = href.clone();
                let href_key = href;
                link = link
                    .on_press(move |_| {
                        let _ = cb.try_call(href_press.clone());
                    })
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        if is_link_activation_key(cx.event()) {
                            cx.prevent_default();
                            cx.stop_propagation();
                            let _ = cb.try_call(href_key.clone());
                        }
                    });
            } else if !PlatformKind::runtime().is_web() {
                let href_press = href.clone();
                let href_key = href;
                link = link
                    .on_press(move |_| {
                        let _ = try_open_external_url(&href_press);
                    })
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        if is_link_activation_key(cx.event()) {
                            cx.prevent_default();
                            cx.stop_propagation();
                            let _ = try_open_external_url(&href_key);
                        }
                    });
            }

            AnyView::new(link)
        },
    );

    AttributedText::builder()
        .text_align(text_align)
        .font_size(font_size)
        .line_height_ratio(line_height_ratio)
        .test_id(test_id)
        .nv_style(nv_style)
        .with(with)
        .children(AnyView::new(runs))
        .build()
}
