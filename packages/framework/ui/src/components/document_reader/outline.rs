//! Sticky desktop and collapsible mobile outline rail rendering for [`super::DocumentReader`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexDirection, InteractionEvent};
use nativeview_reactive::{CopyProp, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AlignSelf, AriaCurrent, AriaRole};
use nativeview_tables::StylePatchExt;
use nativeview_view::{AriaProps, For, ModifierList, Node, OptTextProp, Text, View};

use crate::components::document_reader::state::{
    DocumentReaderAction, DocumentReaderHandle, OutlineItem,
};
use crate::components::interactive::{with_subtle_nav_states, InteractionProps};
use crate::components::roles::accent_indicator;
use crate::parts::is_activation_key;
use crate::theme::{use_theme, Layer};

/// Renders the sticky desktop outline navigation rail for [`super::DocumentReader`].
pub fn render_desktop_outline(
    reader: DocumentReaderHandle,
    outline_label: CopyProp<Option<Cow<'static, str>>>,
    select_id: impl Fn(String) + Copy + 'static,
) -> impl View {
    Node::new()
        .test_id("document-reader-outline")
        .data_slot("document-reader-outline")
        .aria(
            AriaProps::new()
                .role(AriaRole::Navigation)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(outline_label.get().unwrap_or(Cow::Borrowed("Contents")))
                }))),
        )
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.xs)
                .width_px(240.0)
                .flex_shrink(0.0)
                .position_sticky()
                .inset_top_px(t.spacing.lg)
                .align_self(AlignSelf::FlexStart)
                .z_index(Layer::Sticky.z())
                .padding_xy(t.spacing.sm, t.spacing.sm)
                .bg(t.surface.subtle)
                .border(1.0, t.border.subtle)
                .radius(t.radius.md)
                .at_with(MediaQuery::compact(), |p| {
                    p.position_static().width_pct(100.0)
                })
        })
        .child(
            Text(move || {
                outline_label
                    .get()
                    .unwrap_or(Cow::Borrowed("Contents"))
                    .into_owned()
            })
            .data_slot("document-reader-outline-title")
            .style(move || {
                let t = use_theme();
                TypedStyle::new()
                    .color(t.text.tertiary)
                    .font_size(t.typography.caption.size)
                    .font_weight(600)
                    .padding_xy(t.spacing.xs, 2.0)
            }),
        )
        .child(render_outline_entries(reader, select_id, false))
}

/// Renders interactive outline navigation entries for [`super::DocumentReader`].
pub fn render_outline_entries(
    reader: DocumentReaderHandle,
    select_id: impl Fn(String) + Copy + 'static,
    collapse_on_pick: bool,
) -> impl View {
    For::new(
        move || reader.outline(),
        |item: &OutlineItem| item.id.clone(),
        move |item_sig: ReadSignal<OutlineItem>| {
            let item_snap = item_sig.get();
            let item_id = item_snap.id.clone();
            let item_level = item_snap.level;
            let href = item_snap
                .href
                .clone()
                .or_else(|| Some(format!("#{}", item_snap.id)));
            let mods = {
                #[cfg(feature = "linking")]
                {
                    if let Some(url) = href.filter(|u| !u.is_empty()) {
                        ModifierList::new()
                            .with(crate::components::primitives::link_href_modifier(url))
                    } else {
                        ModifierList::new()
                    }
                }
                #[cfg(not(feature = "linking"))]
                {
                    let _ = href;
                    ModifierList::new()
                }
            };

            let id_aria = item_id.clone();
            let id_style = item_id.clone();
            let id_press = item_id.clone();
            let id_key = item_id.clone();
            let tid = format!("document-reader-outline-item-{item_id}");

            Node::new()
                .test_id(tid)
                .data_slot("document-reader-outline-item")
                .with(mods)
                .aria(AriaProps::new().role(AriaRole::Link).current(move || {
                    reader
                        .with_state(|s| s.is_active(&id_aria))
                        .then_some(AriaCurrent::Location)
                }))
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |_| {
                    select_id(id_press.clone());
                    if collapse_on_pick {
                        reader.set_outline_expanded(false);
                    }
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let ev = cx.event();
                    if is_activation_key(ev) {
                        cx.stop_propagation();
                        select_id(id_key.clone());
                        if collapse_on_pick {
                            reader.set_outline_expanded(false);
                        }
                    } else if ev.key() == "ArrowDown" {
                        cx.stop_propagation();
                        let _ = reader.apply(DocumentReaderAction::NextSection);
                    } else if ev.key() == "ArrowUp" {
                        cx.stop_propagation();
                        let _ = reader.apply(DocumentReaderAction::PrevSection);
                    } else if ev.key() == "Home" {
                        cx.stop_propagation();
                        let _ = reader.apply(DocumentReaderAction::FirstSection);
                    } else if ev.key() == "End" {
                        cx.stop_propagation();
                        let _ = reader.apply(DocumentReaderAction::LastSection);
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let active = reader.with_state(|s| s.is_active(&id_style));
                    let indent =
                        t.spacing.xs + f32::from(item_level.saturating_sub(1)) * t.spacing.md;
                    let base = TypedStyle::new()
                        .width_pct(100.0)
                        .padding_xy(t.spacing.xs, 4.0)
                        .padding_inline_start(indent)
                        .radius(t.radius.sm)
                        .border_start_width(2.0)
                        .border_start_color(if active {
                            accent_indicator(&t)
                        } else {
                            ColorRgba::TRANSPARENT
                        })
                        .bg(if active {
                            t.status.accent.subtle
                        } else {
                            ColorRgba::TRANSPARENT
                        })
                        .color(if active {
                            t.status.accent.text
                        } else {
                            t.text.secondary
                        })
                        .font_size(t.typography.label.size)
                        .font_weight(if active { 600 } else { 400 });
                    with_subtle_nav_states(base, &t, active)
                })
                .child(Text(move || item_sig.get().label))
        },
    )
}
