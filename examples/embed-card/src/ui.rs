//! Interactive fine-grained reactive UI for `EmbedCard`: `TypedStyle` + `:hover`/`:active` state
//! rules, direct `nativeview-svg` table effect on `LeafNode`, structured `CardBadge`, keyed tag
//! chips, and binary outbound event emission.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, NodeId, SurfaceId, TimestampUs};
use nativeview_app::{HostEventEmitter, HostProps};
use nativeview_reactive::{LocalSignal, Memo, Signal, StoredValue, try_use_context};
use nativeview_style::TypedStyle;
use nativeview_svg::{FillRule, Paint, Svg, SvgPicture, VectorShape, parse_svg_path_data};
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::FlexWrap;
use nativeview_view::prelude::*;

use crate::EmbedCardState;
use crate::spec::{
    CardBadge, EmbedCardProps, ThemeTone, emit_embed_card_on_increment,
    emit_embed_card_on_tag_select,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct TonePalette {
    surface_bg: ColorRgba,
    border: ColorRgba,
    accent: ColorRgba,
    accent_hover: ColorRgba,
    accent_active: ColorRgba,
    chip_bg: ColorRgba,
    chip_hover: ColorRgba,
    chip_active: ColorRgba,
    text_primary: ColorRgba,
    text_muted: ColorRgba,
}

fn palette_for(tone: ThemeTone) -> TonePalette {
    match tone {
        ThemeTone::Ocean => TonePalette {
            surface_bg: ColorRgba::rgb(15, 23, 42),
            border: ColorRgba::rgb(51, 65, 85),
            accent: ColorRgba::rgb(14, 165, 233),
            accent_hover: ColorRgba::rgb(56, 189, 248),
            accent_active: ColorRgba::rgb(2, 132, 199),
            chip_bg: ColorRgba::rgb(30, 41, 59),
            chip_hover: ColorRgba::rgb(51, 65, 85),
            chip_active: ColorRgba::rgb(14, 116, 144),
            text_primary: ColorRgba::rgb(248, 250, 252),
            text_muted: ColorRgba::rgb(148, 163, 184),
        },
        ThemeTone::Sunset => TonePalette {
            surface_bg: ColorRgba::rgb(35, 19, 26),
            border: ColorRgba::rgb(107, 45, 68),
            accent: ColorRgba::rgb(249, 115, 22),
            accent_hover: ColorRgba::rgb(251, 146, 60),
            accent_active: ColorRgba::rgb(234, 88, 12),
            chip_bg: ColorRgba::rgb(63, 29, 43),
            chip_hover: ColorRgba::rgb(91, 41, 62),
            chip_active: ColorRgba::rgb(194, 65, 12),
            text_primary: ColorRgba::rgb(255, 247, 237),
            text_muted: ColorRgba::rgb(253, 186, 116),
        },
        ThemeTone::Forest => TonePalette {
            surface_bg: ColorRgba::rgb(14, 31, 24),
            border: ColorRgba::rgb(35, 78, 60),
            accent: ColorRgba::rgb(16, 185, 129),
            accent_hover: ColorRgba::rgb(52, 211, 153),
            accent_active: ColorRgba::rgb(5, 150, 105),
            chip_bg: ColorRgba::rgb(22, 52, 40),
            chip_hover: ColorRgba::rgb(32, 74, 57),
            chip_active: ColorRgba::rgb(4, 120, 87),
            text_primary: ColorRgba::rgb(236, 253, 245),
            text_muted: ColorRgba::rgb(167, 243, 208),
        },
    }
}

fn spark_icon_picture() -> SvgPicture {
    let cmds =
        parse_svg_path_data("M12 2 L14.8 9.2 L22 12 L14.8 14.8 L12 22 L9.2 14.8 L2 12 L9.2 9.2 Z");
    let shape = VectorShape::filled(cmds, Paint::CURRENT_COLOR).with_fill_rule(FillRule::NonZero);
    SvgPicture::new((0.0, 0.0, 24.0, 24.0), vec![shape])
}

#[component]
pub fn EmbedCardView() -> impl View {
    let host_props = try_use_context::<HostProps>();
    let emitter = StoredValue::new(try_use_context::<HostEventEmitter>());
    let count = try_use_context::<EmbedCardState>()
        .map(|s| s.count)
        .unwrap_or_else(|| Signal::new(0i32));
    let selected_tag = LocalSignal::new(Option::<String>::None);

    let props = Memo::new(move || {
        host_props
            .as_ref()
            .and_then(|hp| hp.decode_bin(EmbedCardProps::decode_props_bin).ok())
            .unwrap_or_default()
    });
    let title = Memo::new(move || props.with(|p| p.title.clone()));
    let palette = Memo::new(move || palette_for(props.with(|p| p.tone)));
    let badge = Memo::new(move || props.with(|p| p.badge.clone()));
    let has_tags = Memo::new(move || props.with(|p| !p.tags.is_empty()));
    let indexed_tags = Memo::new(move || {
        props.with(|p| p.tags.iter().cloned().enumerate().collect::<Vec<(usize, String)>>())
    });
    let status_text = Memo::new(move || {
        selected_tag.with(|sel| {
            sel.as_deref()
                .map(|t| format!("Selected: {t}"))
                .unwrap_or_else(|| "Tap a tag or increment".to_owned())
        })
    });

    let icon_picture = spark_icon_picture();

    view! {
        Node(
            test_id: "embed-card-root",
            style: move || {
                let pal = palette.get();
                TypedStyle::new()
                    .flex_col()
                    .gap(12.0)
                    .padding(16.0)
                    .bg(pal.surface_bg)
                    .border(1.0, pal.border)
                    .border_radius(14.0)
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::SpaceBetween)
                    .gap(10.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align(FlexAlign::Center)
                        .gap(8.0),
                ) {
                    LeafNode(
                        test_id: "embed-card-icon",
                        style: TypedStyle::new().width_px(20.0).height_px(20.0),
                        with: table_effect(palette, move |tx, node, pal: &TonePalette| {
                            tx.edit::<Svg>(node)
                                .picture(Some(&icon_picture))
                                .tint(Some(pal.accent.into()))
                                .mirror_directional(false);
                        }),
                    )
                    Text(
                        title,
                        test_id: "embed-card-title",
                        style: move || {
                            TypedStyle::new()
                                .text_color(palette.get().text_primary)
                                .font_size(16.0)
                                .font_weight(600)
                        },
                    )
                }
                if let Some(CardBadge { label, highlighted }) = badge.get() {
                    Node(
                        test_id: "embed-card-badge",
                        style: move || {
                            let pal = palette.get();
                            TypedStyle::new()
                                .padding_xy(8.0, 4.0)
                                .bg(if highlighted { pal.accent } else { pal.chip_bg })
                                .border_radius(999.0)
                        },
                    ) {
                        Text(
                            label,
                            style: move || {
                                let pal = palette.get();
                                TypedStyle::new()
                                    .text_color(if highlighted {
                                        ColorRgba::rgb(15, 23, 42)
                                    } else {
                                        pal.text_primary
                                    })
                                    .font_size(11.0)
                                    .font_weight(600)
                            },
                        )
                    }
                }
            }
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::SpaceBetween)
                    .gap(12.0),
            ) {
                Node(style: TypedStyle::new().flex_col().gap(2.0)) {
                    Text(
                        "Count: {count}",
                        test_id: "embed-card-count",
                        style: move || {
                            TypedStyle::new()
                                .text_color(palette.get().text_primary)
                                .font_size(22.0)
                                .font_weight(700)
                        },
                    )
                    Text(
                        status_text,
                        test_id: "embed-card-status",
                        style: move || {
                            TypedStyle::new()
                                .text_color(palette.get().text_muted)
                                .font_size(12.0)
                        },
                    )
                }
                Node(
                    test_id: "embed-card-increment",
                    style: move || {
                        let pal = palette.get();
                        TypedStyle::new()
                            .padding_xy(14.0, 8.0)
                            .bg(pal.accent)
                            .border(1.0, ColorRgba::TRANSPARENT)
                            .border_radius(8.0)
                            .cursor(CursorKind::Pointer)
                            .on_hover_with(|p| p.bg(pal.accent_hover))
                            .on_active_with(|p| p.bg(pal.accent_active))
                    },
                    on_press: move |_| {
                        let next = count.get() + 1;
                        count.set(next);
                        emitter.with(|em| {
                            if let Some(em) = em {
                                em.with_batch(|buf| {
                                    let _ = emit_embed_card_on_increment(
                                        SurfaceId::ROOT,
                                        NodeId::ROOT,
                                        TimestampUs(0),
                                        next,
                                        "button".to_owned(),
                                        buf,
                                    );
                                });
                            }
                        });
                    },
                ) {
                    Text(
                        "+1 Increment",
                        style: TypedStyle::new()
                            .text_color(ColorRgba::rgb(15, 23, 42))
                            .font_size(13.0)
                            .font_weight(700),
                    )
                }
            }
            if has_tags.get() {
                Node(
                    test_id: "embed-card-tags",
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    for entry in indexed_tags key (entry.0, entry.1.clone()) {
                        Node(
                            test_id: move || format!("embed-card-tag-{}", entry.with(|(idx, _)| *idx)),
                            style: move || {
                                let pal = palette.get();
                                TypedStyle::new()
                                    .padding_xy(10.0, 4.0)
                                    .bg(pal.chip_bg)
                                    .border(1.0, pal.border)
                                    .border_radius(999.0)
                                    .cursor(CursorKind::Pointer)
                                    .on_hover_with(|p| p.bg(pal.chip_hover))
                                    .on_active_with(|p| p.bg(pal.chip_active))
                            },
                            on_press: move |_| {
                                let (idx, tag_val) = entry.get();
                                selected_tag.set(Some(tag_val.clone()));
                                emitter.with(|em| {
                                    if let Some(em) = em {
                                        em.with_batch(|buf| {
                                            let _ = emit_embed_card_on_tag_select(
                                                SurfaceId::ROOT,
                                                NodeId::ROOT,
                                                TimestampUs(0),
                                                idx as i32,
                                                tag_val.clone(),
                                                buf,
                                            );
                                        });
                                    }
                                });
                            },
                        ) {
                            Text(
                                move || entry.with(|(_, tag)| format!("#{tag}")),
                                style: move || {
                                    TypedStyle::new()
                                        .text_color(palette.get().text_primary)
                                        .font_size(12.0)
                                },
                            )
                        }
                    }
                }
            }
        }
    }
}
