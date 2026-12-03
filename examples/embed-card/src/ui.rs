//! Interactive Dioxus UI for `EmbedCard`: `TypedStyle` + `:hover`/`:active` state rules,
//! inline `nve-svg` vector icon, structured `CardBadge`, tag chips, and binary event emission.

use nve_abi::{NodeId, SurfaceId, TimestampUs};
use nve_dioxus::prelude::*;
use nve_dioxus::{HostCommands, HostEventEmitter, HostProps};
use nve_svg::{FillRule, Paint, Svg, SvgPicture, SvgRow, VectorShape, parse_svg_path_data};

use crate::spec::{
    EmbedCardProps, ThemeTone, emit_embed_card_on_increment, emit_embed_card_on_tag_select,
};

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
    let cmds = parse_svg_path_data("M12 2 L14.8 9.2 L22 12 L14.8 14.8 L12 22 L9.2 14.8 L2 12 L9.2 9.2 Z");
    let shape = VectorShape::filled(cmds, Paint::CURRENT_COLOR).with_fill_rule(FillRule::NonZero);
    SvgPicture::new((0.0, 0.0, 24.0, 24.0), vec![shape])
}

#[allow(non_snake_case)]
pub fn EmbedCardView() -> Element {
    let host_props = try_consume_context::<HostProps>();
    let emitter = try_consume_context::<HostEventEmitter>();
    let commands = try_consume_context::<HostCommands>();

    let props = host_props
        .as_ref()
        .and_then(|hp| hp.decode_view_props(EmbedCardProps::decode_props).ok())
        .unwrap_or_default();

    let mut count = use_signal(|| props.count);
    let mut last_host_count = use_signal(|| props.count);
    if *last_host_count.read() != props.count {
        last_host_count.set(props.count);
        count.set(props.count);
    }

    let mut selected_tag = use_signal(|| Option::<String>::None);

    if let Some(cmds) = &commands {
        for (cmd_name, _payload) in cmds.drain() {
            if cmd_name == "reset_count" || cmd_name == "resetCount" {
                count.set(0);
                if let Some(em) = &emitter {
                    em.with_batch(|buf| {
                        let _ = emit_embed_card_on_increment(
                            SurfaceId::ROOT,
                            NodeId::ROOT,
                            TimestampUs(0),
                            0,
                            "reset".to_owned(),
                            buf,
                        );
                    });
                }
            }
        }
    }

    let pal = palette_for(props.tone);
    let current_count = *count.read();
    let active_tag_text = selected_tag
        .read()
        .as_deref()
        .map(|t| format!("Selected: {t}"))
        .unwrap_or_else(|| "Tap a tag or increment".to_owned());

    let card_style = TypedStyle::new()
        .flex_col()
        .gap(12.0)
        .padding(16.0)
        .bg(pal.surface_bg)
        .border(1.0, pal.border)
        .border_radius(14.0);

    let header_style = TypedStyle::new()
        .flex_row()
        .align(FlexAlign::Center)
        .justify(FlexJustify::SpaceBetween)
        .gap(10.0);

    let title_row_style = TypedStyle::new().flex_row().align(FlexAlign::Center).gap(8.0);
    let icon_style = TypedStyle::new().width_px(20.0).height_px(20.0);
    let title_style = TypedStyle::new()
        .text_color(pal.text_primary)
        .font_size(16.0)
        .font_weight(600);

    let counter_row_style = TypedStyle::new()
        .flex_row()
        .align(FlexAlign::Center)
        .justify(FlexJustify::SpaceBetween)
        .gap(12.0);

    let counter_label_style = TypedStyle::new()
        .text_color(pal.text_primary)
        .font_size(22.0)
        .font_weight(700);

    let subtitle_style = TypedStyle::new()
        .text_color(pal.text_muted)
        .font_size(12.0);

    let button_style = TypedStyle::new()
        .padding_xy(14.0, 8.0)
        .bg(pal.accent)
        .border(1.0, ColorRgba::TRANSPARENT)
        .border_radius(8.0)
        .cursor(CursorKind::Pointer)
        .on_hover_with(|p| p.bg(pal.accent_hover))
        .on_active_with(|p| p.bg(pal.accent_active));

    let button_text_style = TypedStyle::new()
        .text_color(ColorRgba::rgb(15, 23, 42))
        .font_size(13.0)
        .font_weight(700);

    let tags_row_style = TypedStyle::new()
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .gap(8.0);

    let svg_row = SvgRow {
        picture: spark_icon_picture(),
        tint: Some(pal.accent.into()),
        mirror_directional: false,
    };

    let emitter_inc = emitter.clone();

    rsx! {
        view {
            test_id: "embed-card-root",
            nve_style: card_style,
            view {
                nve_style: header_style,
                view {
                    nve_style: title_row_style,
                    view {
                        test_id: "embed-card-icon",
                        nve_style: icon_style,
                        nve_table: table_attr::<Svg, _>(svg_row, SvgRow::write),
                    }
                    text {
                        test_id: "embed-card-title",
                        nve_style: title_style,
                        "{props.title}"
                    }
                }
                if let Some(badge) = props.badge.as_ref() {
                    view {
                        test_id: "embed-card-badge",
                        nve_style: TypedStyle::new()
                            .padding_xy(8.0, 4.0)
                            .bg(if badge.highlighted { pal.accent } else { pal.chip_bg })
                            .border_radius(999.0),
                        text {
                            nve_style: TypedStyle::new()
                                .text_color(if badge.highlighted { ColorRgba::rgb(15, 23, 42) } else { pal.text_primary })
                                .font_size(11.0)
                                .font_weight(600),
                            "{badge.label}"
                        }
                    }
                }
            }
            view {
                nve_style: counter_row_style,
                view {
                    nve_style: TypedStyle::new().flex_col().gap(2.0),
                    text {
                        test_id: "embed-card-count",
                        nve_style: counter_label_style,
                        "Count: {current_count}"
                    }
                    text {
                        test_id: "embed-card-status",
                        nve_style: subtitle_style,
                        "{active_tag_text}"
                    }
                }
                view {
                    test_id: "embed-card-increment",
                    nve_style: button_style,
                    onpress: move |_| {
                        let next = *count.read() + 1;
                        count.set(next);
                        if let Some(em) = &emitter_inc {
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
                    },
                    text {
                        nve_style: button_text_style,
                        "+1 Increment"
                    }
                }
            }
            if !props.tags.is_empty() {
                view {
                    test_id: "embed-card-tags",
                    nve_style: tags_row_style,
                    for (idx, tag) in props.tags.iter().enumerate() {
                        {
                            let tag_val = tag.clone();
                            let tag_label = tag.clone();
                            let em_tag = emitter.clone();
                            let chip_style = TypedStyle::new()
                                .padding_xy(10.0, 4.0)
                                .bg(pal.chip_bg)
                                .border(1.0, pal.border)
                                .border_radius(999.0)
                                .cursor(CursorKind::Pointer)
                                .on_hover_with(|p| p.bg(pal.chip_hover))
                                .on_active_with(|p| p.bg(pal.chip_active));
                            let chip_text_style = TypedStyle::new()
                                .text_color(pal.text_primary)
                                .font_size(12.0);
                            rsx! {
                                view {
                                    key: "{idx}-{tag_label}",
                                    test_id: "embed-card-tag-{idx}",
                                    nve_style: chip_style,
                                    onpress: move |_| {
                                        selected_tag.set(Some(tag_val.clone()));
                                        if let Some(em) = &em_tag {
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
                                    },
                                    text {
                                        nve_style: chip_text_style,
                                        "#{tag_label}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
