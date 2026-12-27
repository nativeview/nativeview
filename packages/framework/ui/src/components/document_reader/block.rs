//! Individual anchorable section block, margin-number gutter, and annotation badge rendering for
//! [`super::DocumentReader`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_reactive::{untrack, Callback, CopyProp, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, TextAlign};
use nativeview_view::{AnyView, AriaProps, For, IntoAnyView, ModifierList, Node, Show, Text, View};

use crate::components::actions::Badge;
use crate::components::document_reader::state::{DocumentReaderHandle, ReaderBadge, ReaderBlock};
use crate::components::interactive::{with_subtle_nav_states, InteractionProps};
use crate::components::roles::accent_indicator;
use crate::parts::{html_data_attrs_mod, is_activation_key};
use crate::theme::{use_theme, FontStack};

/// Context passed to a custom [`super::DocumentReader`] `render_block` renderer callback.
#[derive(Clone)]
pub struct ReaderBlockRenderContext {
    /// Block metadata and plain text payload.
    pub block: ReaderBlock,
    /// Whether this block is the currently active/selected section.
    pub active: bool,
    /// Invoke to mark this block as active.
    pub select: Callback<()>,
}

/// Renders one anchorable section block with optional margin-number gutter and annotation badges.
pub fn render_block_view(
    reader: DocumentReaderHandle,
    block_sig: ReadSignal<ReaderBlock>,
    serif_prose: CopyProp<bool>,
    render_block: Option<Callback<ReaderBlockRenderContext, AnyView>>,
    select_id: impl Fn(String) + Copy + 'static,
) -> impl View {
    let block_snap = block_sig.get();
    let block_id = block_snap.id.clone();
    let anchor_href = block_snap
        .anchor_href
        .clone()
        .unwrap_or_else(|| format!("#{}", block_snap.id));

    let id_active_style = block_id.clone();
    let id_active_data = block_id.clone();
    let id_select_gutter = block_id.clone();
    let id_select_gutter_key = block_id.clone();
    let id_select_body = block_id.clone();
    let id_custom = block_id.clone();

    let margin_gutter = Show::new(
        move || reader.show_margin_rail(),
        move || {
            let link_mods = {
                #[cfg(feature = "linking")]
                {
                    if !anchor_href.is_empty() {
                        ModifierList::new().with(
                            crate::components::primitives::link_href_modifier(anchor_href.clone()),
                        )
                    } else {
                        ModifierList::new()
                    }
                }
                #[cfg(not(feature = "linking"))]
                {
                    let _ = &anchor_href;
                    ModifierList::new()
                }
            };

            let gid = id_select_gutter.clone();
            let gid_key = id_select_gutter_key.clone();
            let tid = format!("document-reader-margin-{gid}");
            Node::new()
                .test_id(tid)
                .data_slot("document-reader-margin-gutter")
                .with(link_mods)
                .aria(AriaProps::new().role(AriaRole::Link).label(move || {
                    let b = block_sig.get();
                    let label = b.margin_label.as_deref().unwrap_or(&b.id);
                    format!("Link to block {label}")
                }))
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |_| select_id(gid.clone()))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        select_id(gid_key.clone());
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let b = block_sig.get();
                    let active = reader.with_state(|s| s.is_active(&b.id));
                    let base = TypedStyle::new()
                        .min_width_px(44.0)
                        .flex_shrink(0.0)
                        .padding_xy(4.0, 2.0)
                        .radius(t.radius.sm)
                        .text_align(TextAlign::End)
                        .color(if active {
                            t.status.accent.text
                        } else {
                            t.text.tertiary
                        })
                        .font_family(FontStack::Mono.css())
                        .font_size(t.typography.caption.size)
                        .font_weight(if active { 600 } else { 500 });
                    with_subtle_nav_states(base, &t, active)
                })
                .child(Text(move || {
                    block_sig.get().margin_label.unwrap_or_default()
                }))
        },
    );

    let heading_view = Show::new(
        move || {
            block_sig
                .get()
                .heading
                .as_deref()
                .is_some_and(|h| !h.is_empty())
        },
        move || {
            let level = block_sig.get().level.clamp(1, 6);
            Text(move || block_sig.get().heading.unwrap_or_default())
                .data_slot("document-reader-block-heading")
                .aria(AriaProps::new().role(AriaRole::Heading).level(level))
                .style(move || {
                    let t = use_theme();
                    let role = if level <= 2 {
                        t.typography.title
                    } else {
                        t.typography.body
                    };
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_family(role.family.css())
                        .font_size(role.size)
                        .font_weight(600)
                        .line_height_ratio(role.line_height)
                })
        },
    );

    let badges_view = Show::new(
        move || !block_sig.get().badges.is_empty(),
        move || {
            let pills = For::new(
                move || {
                    block_sig
                        .get()
                        .badges
                        .into_iter()
                        .enumerate()
                        .collect::<Vec<(usize, ReaderBadge)>>()
                },
                |(i, b): &(usize, ReaderBadge)| (*i, b.label.clone()),
                move |badge_sig: ReadSignal<(usize, ReaderBadge)>| {
                    let (_, badge) = badge_sig.get();
                    let b_mods = {
                        #[cfg(feature = "linking")]
                        {
                            if let Some(url) = badge.href.filter(|u| !u.is_empty()) {
                                ModifierList::new()
                                    .with(crate::components::primitives::link_href_modifier(url))
                            } else {
                                ModifierList::new()
                            }
                        }
                        #[cfg(not(feature = "linking"))]
                        {
                            ModifierList::new()
                        }
                    };
                    Badge::builder()
                        .label(badge.label)
                        .variant(badge.variant)
                        .subtle(true)
                        .with(b_mods)
                        .build()
                },
            );
            Node::new()
                .data_slot("document-reader-block-badges")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                })
                .child(pills)
        },
    );

    let body_content: AnyView = if let Some(renderer) = render_block {
        let block_for_cb = block_sig.get();
        let active_now = untrack(|| reader.with_state(|s| s.is_active(&id_custom)));
        let id_cb = id_custom.clone();
        let ctx = ReaderBlockRenderContext {
            block: block_for_cb,
            active: active_now,
            select: Callback::new(move |()| select_id(id_cb.clone())),
        };
        renderer
            .try_call(ctx)
            .unwrap_or_else(|| default_body_view(block_sig, serif_prose).into_any_view())
    } else {
        default_body_view(block_sig, serif_prose).into_any_view()
    };

    let data_mod = html_data_attrs_mod(move || {
        let b = block_sig.get();
        let active = reader.with_state(|s| s.is_active(&id_active_data));
        vec![
            (
                "active".to_owned(),
                if active { "true" } else { "false" }.to_owned(),
            ),
            (
                "highlighted".to_owned(),
                if b.highlighted { "true" } else { "false" }.to_owned(),
            ),
        ]
    });

    Node::new()
        .debug_id(block_id.clone())
        .test_id(format!("document-reader-block-{block_id}"))
        .data_slot("document-reader-block")
        .with(data_mod)
        .on_press(move |_| select_id(id_select_body.clone()))
        .style(move || {
            let t = use_theme();
            let b = block_sig.get();
            let active = reader.with_state(|s| s.is_active(&id_active_style));
            let (bg, bar_color) = if active {
                (t.status.accent.subtle, accent_indicator(&t))
            } else if b.highlighted {
                (t.status.warning.subtle, t.status.warning.text)
            } else {
                (ColorRgba::TRANSPARENT, ColorRgba::TRANSPARENT)
            };
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::FlexStart)
                .gap(t.spacing.sm)
                .width_pct(100.0)
                .padding_xy(t.spacing.sm, t.spacing.sm)
                .border_start_width(3.0)
                .border_start_color(bar_color)
                .radius(t.radius.sm)
                .bg(bg)
        })
        .child(margin_gutter)
        .child(
            Node::new()
                .data_slot("document-reader-block-body")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Column)
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .gap(t.spacing.xs)
                })
                .child(
                    Node::new()
                        .style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .flex_direction(FlexDirection::Row)
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(t.spacing.xs)
                        })
                        .child(heading_view)
                        .child(badges_view),
                )
                .child(body_content),
        )
}

fn default_body_view(block_sig: ReadSignal<ReaderBlock>, serif_prose: CopyProp<bool>) -> impl View {
    Show::new(
        move || !block_sig.get().body.is_empty(),
        move || {
            Text(move || block_sig.get().body)
                .data_slot("document-reader-prose")
                .style(move || {
                    let t = use_theme();
                    let style = if serif_prose.get() {
                        t.typography.serif_body
                    } else {
                        t.typography.docs_body
                    };
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_family(style.family.css())
                        .font_size(style.size)
                        .font_weight(style.weight)
                        .line_height_ratio(style.line_height)
                })
        },
    )
}
