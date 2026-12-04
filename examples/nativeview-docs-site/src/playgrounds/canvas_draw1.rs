//! Interactive `"canvas-draw1"` demo driving one shared `CanvasPainter` via `write_canvas` (direct
//! in-process or flat `DrawList` `nv.res.draw_list` streams) across Skia, HTML5 Canvas2D,
//! CoreGraphics, and Flutter/Compose.

use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_canvas::{
    write_canvas, Canvas, CanvasPaintSize, CanvasPainter, DirectCanvasRegistry, DrawList,
};
use nativeview_reactive::{try_use_context, LocalSignal, Memo, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Accent, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Theme, use_theme, with_alpha,
};
use nativeview_view::modifier::table_effect;
use nativeview_view::{component, AnyView, AriaProps, Node, Text, View};

static DEMO_RECORDED_GEN: AtomicU32 = AtomicU32::new(1);

pub const CANVAS_DRAW1_SOURCE: &str = r#"use nativeview_canvas::{write_canvas, CanvasPaintSize, CanvasPainter, DirectCanvasRegistry};
use nativeview_reactive::try_use_context;
use nativeview_style::TypedStyle;
use nativeview_ui::{Theme, use_theme, with_alpha};
use nativeview_view::modifier::table_effect;
use nativeview_view::Node;

fn paint_scene(p: &mut (impl CanvasPainter + ?Sized), size: CanvasPaintSize, theme: &Theme) {
    p.clear(theme.surface.sunken);
    p.fill_rounded_rect(18.0, 20.0, (size.width - 36.0).max(40.0), 74.0, 12.0, with_alpha(theme.status.accent.solid, 44));
    p.stroke_polyline(&[(24.0, 118.0), (110.0, 76.0), (210.0, 96.0), (320.0, 42.0)], 2.5, theme.status.accent.text);
    p.fill_circle(320.0, 42.0, 7.0, theme.status.info.text);
}

let direct = try_use_context::<DirectCanvasRegistry>();
Node::new()
    .with(table_effect(move || use_theme(), move |tx, node, theme| {
        let theme = *theme;
        write_canvas(tx, node, direct.as_ref(), CanvasPaintSize::new(536.0, 152.0), move |p, size| {
            paint_scene(p, size, &theme);
        });
    }))
    .style(TypedStyle::new().width_pct(100.0).height_px(152.0).radius(8.0))"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SceneMode {
    Sparkline,
    Bars,
    Geometry,
}

impl SceneMode {
    const fn op_count(self) -> u32 {
        match self {
            Self::Sparkline => 16,
            Self::Bars => 22,
            Self::Geometry => 9,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaletteChoice {
    Cyan,
    Violet,
    Emerald,
}

const PINK: Accent = Accent::new(350.0, 0.17, 0.76);

impl PaletteChoice {
    const fn label(self) -> &'static str {
        match self {
            Self::Cyan => "Cyber Cyan",
            Self::Violet => "Linear Violet",
            Self::Emerald => "Emerald",
        }
    }

    fn colors(self, theme: &Theme) -> (ColorRgba, ColorRgba, ColorRgba) {
        let (primary, secondary) = match self {
            Self::Cyan => (Accent::CYAN, Accent::INDIGO),
            Self::Violet => (Accent::VIOLET, PINK),
            Self::Emerald => (Accent::GREEN, Accent::CYAN),
        };
        let primary = theme.with_accent(primary).status.accent;
        let secondary = theme.with_accent(secondary).status.accent.text;
        let area_fill = with_alpha(primary.solid, 48);
        (primary.text, secondary, area_fill)
    }
}

fn paint_demo_scene(
    p: &mut (impl CanvasPainter + ?Sized),
    size: CanvasPaintSize,
    theme: &Theme,
    mode: SceneMode,
    palette: PaletteChoice,
    stroke_width: f32,
) {
    let (primary, secondary, tint) = palette.colors(theme);
    let bg = theme.surface.sunken;
    let grid = theme.border.subtle;

    p.clear(bg);

    let right = (size.width - 14.0).max(14.0);
    for y in [36.0f32, 76.0, 116.0] {
        p.stroke_line(14.0, y, right, y, 1.0, grid);
    }

    match mode {
        SceneMode::Sparkline => {
            let pts = [
                (20.0, 118.0),
                (76.0, 96.0),
                (132.0, 108.0),
                (188.0, 62.0),
                (244.0, 74.0),
                (300.0, 42.0),
                (356.0, 56.0),
                (412.0, 30.0),
                (468.0, 38.0),
                (510.0, 22.0),
            ];
            p.fill_rounded_rect(18.0, 18.0, 158.0, 42.0, 8.0, tint);
            p.stroke_polyline(&pts, stroke_width, primary);
            for &(x, y) in &pts {
                p.fill_circle(x, y, stroke_width + 2.0, secondary);
            }
        }
        SceneMode::Bars => {
            let heights = [48.0f32, 72.0, 56.0, 96.0, 82.0, 110.0, 68.0, 102.0, 88.0];
            for (idx, h) in heights.into_iter().enumerate() {
                let x = 24.0 + (idx as f32) * 54.0;
                let y = 134.0 - h;
                let color = if idx % 2 == 0 { primary } else { secondary };
                p.fill_rounded_rect(x, y, 36.0, h, 6.0, color);
                p.stroke_line(x, y, x + 36.0, y, stroke_width, theme.surface.base);
            }
        }
        SceneMode::Geometry => {
            p.fill_rounded_rect(26.0, 26.0, 144.0, 96.0, 16.0, tint);
            p.fill_circle(236.0, 76.0, 44.0, primary);
            p.fill_circle(272.0, 76.0, 30.0, secondary);
            p.stroke_polyline(
                &[
                    (336.0, 118.0),
                    (388.0, 26.0),
                    (440.0, 118.0),
                    (336.0, 118.0),
                ],
                stroke_width,
                primary,
            );
            p.fill_rounded_rect(462.0, 32.0, 44.0, 88.0, 10.0, secondary);
        }
    }
}

#[component]
pub fn CanvasDraw1Demo() -> impl View {
    let direct = try_use_context::<DirectCanvasRegistry>();
    let mode = LocalSignal::new(SceneMode::Sparkline);
    let palette = LocalSignal::new(PaletteChoice::Cyan);
    let stroke_w = Signal::new(2.5f32);

    let fallback = CanvasPaintSize::new(536.0, 152.0);
    let is_direct = direct.is_some();

    let recorded_memo = Memo::new(move || {
        let theme = use_theme();
        let cur_mode = mode.get();
        let cur_pal = palette.get();
        let cur_stroke = stroke_w.get();
        (!is_direct).then(|| {
            DrawList::record(|p| {
                paint_demo_scene(p, fallback, &theme, cur_mode, cur_pal, cur_stroke);
            })
        })
    });

    let stream_caption = if is_direct {
        "Direct CanvasPainter (zero IR)"
    } else {
        "Binary vector stream"
    };

    let direct_for_write = direct;
    let canvas_mod = table_effect(
        move || {
            (
                recorded_memo.get(),
                use_theme(),
                mode.get(),
                palette.get(),
                stroke_w.get(),
            )
        },
        move |tx, node, (recorded_list, theme, cur_mode, cur_pal, cur_stroke)| {
            if let Some(list) = recorded_list.as_ref() {
                let next_gen = DEMO_RECORDED_GEN
                    .fetch_add(1, Ordering::Relaxed)
                    .wrapping_add(1)
                    .max(1);
                tx.edit::<Canvas>(node)
                    .draw_list_ephemeral(list)
                    .generation(next_gen);
            } else {
                let theme = *theme;
                let cur_mode = *cur_mode;
                let cur_pal = *cur_pal;
                let cur_stroke = *cur_stroke;
                write_canvas(
                    tx,
                    node,
                    direct_for_write.as_ref(),
                    fallback,
                    move |p, size| {
                        paint_demo_scene(p, size, &theme, cur_mode, cur_pal, cur_stroke);
                    },
                );
            }
        },
    );

    let mode_buttons: Vec<AnyView> = [
        ("sparkline", "Sparkline", SceneMode::Sparkline),
        ("bars", "Bars", SceneMode::Bars),
        ("geometry", "Geometry", SceneMode::Geometry),
    ]
    .into_iter()
    .map(|(id, lbl, m)| {
        AnyView::new(
            Button::new()
                .test_id(format!("pg-canvas-mode-{id}"))
                .variant(move || {
                    if mode.get() == m {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    }
                })
                .size(ButtonSize::Sm)
                .on_press(move |_| mode.set(m))
                .children(Text(lbl)),
        )
    })
    .collect();

    let pal_buttons: Vec<AnyView> = [
        ("cyan", "Cyan", PaletteChoice::Cyan),
        ("violet", "Violet", PaletteChoice::Violet),
        ("emerald", "Emerald", PaletteChoice::Emerald),
    ]
    .into_iter()
    .map(|(id, lbl, p)| {
        AnyView::new(
            Button::new()
                .test_id(format!("pg-canvas-pal-{id}"))
                .variant(move || {
                    if palette.get() == p {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Outline
                    }
                })
                .size(ButtonSize::Sm)
                .on_press(move |_| palette.set(p))
                .children(Text(lbl)),
        )
    })
    .collect();

    Node::new()
        .test_id("pg-canvas-root")
        .style(TypedStyle::col().width_pct(100.0).gap(12.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0)
                                .align(FlexAlign::Center),
                        )
                        .child(
                            Badge::new(move || {
                                let op_count = recorded_memo.with(|list| {
                                    list.as_ref()
                                        .map_or_else(|| mode.get().op_count(), DrawList::op_count)
                                });
                                if is_direct {
                                    format!("Direct Ops: {op_count}")
                                } else {
                                    format!("DrawList Ops: {op_count}")
                                }
                            })
                            .test_id("pg-canvas-ops")
                            .variant(BadgeVariant::Accent),
                        )
                        .child(
                            Badge::new(move || {
                                if is_direct {
                                    "Direct In-Process (0 B IR)".to_string()
                                } else {
                                    let byte_len = recorded_memo.with(|list| {
                                        list.as_ref().map_or(0, DrawList::byte_len)
                                    });
                                    format!("Binary IR: {byte_len} B")
                                }
                            })
                            .test_id("pg-canvas-bytes")
                            .variant(BadgeVariant::Success),
                        )
                        .child(
                            Badge::new(move || palette.get().label())
                                .test_id("pg-canvas-palette")
                                .variant(BadgeVariant::Neutral),
                        ),
                )
                .child(Text(stream_caption).style(move || {
                    TypedStyle::new()
                        .font_size(11.0)
                        .color(use_theme().text.tertiary)
                })),
        )
        .child(
            Node::new()
                .test_id("pg-canvas-surface")
                .aria(AriaProps::new().label("Interactive DrawList vector canvas"))
                .with(canvas_mod)
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(152.0)
                        .radius(8.0)
                        .border(1.0, theme.border.default)
                        .bg(theme.surface.sunken)
                }),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                        .children(mode_buttons),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                        .children(pal_buttons)
                        .child(
                            Button::new()
                                .test_id("pg-canvas-stroke")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Sm)
                                .on_press(move |_| {
                                    let cur = stroke_w.get();
                                    let next = if cur < 2.0 {
                                        2.5
                                    } else if cur < 3.5 {
                                        4.0
                                    } else {
                                        1.5
                                    };
                                    stroke_w.set(next);
                                })
                                .children(Text(move || format!("Stroke {:.1}px", stroke_w.get()))),
                        ),
                ),
        )
}
