//! Frame / Layout / Paint / GPU stacked timing waterfall & flamegraph card.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};
use nativeview_view::{Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::perf::{
    format_us, summarize_frames, FrameTimingSample, PerfMemorySnapshot, FRAME_BUDGET_120FPS_US,
    FRAME_BUDGET_60FPS_US,
};
use crate::state::DevToolsState;
use crate::MONO_FONT;

const COLOR_FLUSH: ColorRgba = ColorRgba::rgb(168, 85, 247); // violet
const COLOR_LAYOUT: ColorRgba = ColorRgba::rgb(59, 130, 246); // blue
const COLOR_PAINT: ColorRgba = ColorRgba::rgb(16, 185, 129); // emerald
const COLOR_GPU: ColorRgba = ColorRgba::rgb(245, 158, 11); // amber
const COLOR_PRESENT: ColorRgba = ColorRgba::rgb(100, 116, 139); // slate

/// Renders the Frame / Layout / Paint / GPU waterfall & KPI summary section.
pub(crate) fn waterfall_section_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    perf: &PerfMemorySnapshot,
    selected_frame: Option<u64>,
) -> impl View + use<P> {
    let has_frames = !perf.frames.is_empty();
    let kpis = summarize_frames(&perf.frames);
    let source_badge = if perf.from_host_plugin {
        let backend = perf
            .atlas
            .as_ref()
            .map(|a| a.backend.as_str())
            .unwrap_or("Host GPU");
        format!("Live · {backend}")
    } else {
        "Flush-only (no nv.perf)".to_owned()
    };

    let fps_text = if !has_frames {
        "—".to_owned()
    } else if perf.from_host_plugin {
        format!("{:.0}", kpis.fps)
    } else {
        "Flush-only".to_owned()
    };
    let p50_text = if has_frames { format_us(kpis.p50_us) } else { "—".to_owned() };
    let p95_text = if has_frames { format_us(kpis.p95_us) } else { "—".to_owned() };
    let max_text = if has_frames { format_us(kpis.max_us) } else { "—".to_owned() };
    let drop_text = if has_frames { kpis.dropped_frames.to_string() } else { "—".to_owned() };

    let mut card = Node::new()
        .test_id("nv-dt-perf-waterfall")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(8.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(
                            Node::new()
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .font_size(11.0)
                                        .font_weight(700)
                                        .text_color(p.text)
                                })
                                .child(Text("Frame / Layout / Paint / GPU Waterfall")),
                        )
                        .child(
                            Node::new()
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .padding_xy(5.0, 1.0)
                                        .border_radius(3.0)
                                        .bg(p.bg_elevated)
                                        .font_family(MONO_FONT)
                                        .font_size(9.5)
                                        .text_color(p.text_muted)
                                })
                                .child(Text(source_badge)),
                        ),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(8.0),
                        )
                        .child(legend_dot("Flush", COLOR_FLUSH, pal))
                        .child(legend_dot("Layout", COLOR_LAYOUT, pal))
                        .child(legend_dot("Paint", COLOR_PAINT, pal))
                        .child(legend_dot("GPU", COLOR_GPU, pal))
                        .child(legend_dot("Present", COLOR_PRESENT, pal)),
                ),
        )
        .child(
            Node::new()
                .test_id("nv-dt-perf-kpis")
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0),
                )
                .child(kpi_card(
                    if perf.from_host_plugin { "Est. FPS" } else { "Mode" },
                    fps_text,
                    false,
                    pal,
                ))
                .child(kpi_card("P50", p50_text, false, pal))
                .child(kpi_card(
                    "P95",
                    p95_text,
                    has_frames && kpis.p95_us > FRAME_BUDGET_60FPS_US,
                    pal,
                ))
                .child(kpi_card(
                    "Max",
                    max_text,
                    has_frames && kpis.max_us > FRAME_BUDGET_60FPS_US,
                    pal,
                ))
                .child(kpi_card(
                    "Dropped (>16.7ms)",
                    drop_text,
                    has_frames && kpis.dropped_frames > 0,
                    pal,
                )),
        );

    if perf.frames.is_empty() {
        card = card.child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().font_size(10.5).text_color(p.text_muted)
                })
                .child(Text(
                    "No frame timing samples recorded yet. Interact with the app or click Refresh.",
                )),
        );
    } else {
        let scale_us = perf
            .frames
            .iter()
            .map(|f| f.total_us)
            .max()
            .unwrap_or(FRAME_BUDGET_60FPS_US)
            .max(FRAME_BUDGET_60FPS_US);

        let mut rows = Node::new().style(TypedStyle::new().flex_col().gap(4.0));
        for frame in perf.frames.iter().rev().take(16) {
            let is_sel = selected_frame == Some(frame.frame_index);
            rows = rows.child(frame_waterfall_row(
                state.clone(),
                pal,
                frame,
                scale_us,
                is_sel,
            ));
        }
        card = card.child(rows);

        let inspected = selected_frame
            .and_then(|idx| perf.frames.iter().find(|f| f.frame_index == idx))
            .or_else(|| perf.frames.last());
        if let Some(frame) = inspected {
            card = card.child(frame_detail_strip(frame, pal));
        }
    }
    card
}

fn legend_dot<P: Fn() -> DevToolsPalette + Copy + 'static>(
    label: &'static str,
    color: ColorRgba,
    pal: P,
) -> impl View + use<P> {
    Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(4.0),
        )
        .child(
            Node::new().style(
                TypedStyle::new()
                    .width_px(8.0)
                    .height_px(8.0)
                    .border_radius(2.0)
                    .bg(color),
            ),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().font_size(9.5).text_color(p.text_muted)
                })
                .child(Text(label)),
        )
}

fn kpi_card<P: Fn() -> DevToolsPalette + Copy + 'static>(
    label: &'static str,
    val: String,
    alert: bool,
    pal: P,
) -> impl View + use<P> {
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(2.0)
                .padding_xy(8.0, 5.0)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(if alert { p.error } else { p.border })
                .bg(if alert { p.error_bg } else { p.bg_elevated })
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().font_size(9.5).text_color(p.text_muted)
                })
                .child(Text(label)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(12.0)
                        .font_weight(700)
                        .text_color(if alert { p.error } else { p.text })
                })
                .child(Text(val)),
        )
}

/// Computes normalized percentage widths for the 5 frame phases guaranteed to sum to `<= 100%`.
fn normalized_segments(frame: &FrameTimingSample, scale_us: u32) -> [f32; 5] {
    if scale_us == 0 {
        return [0.0; 5];
    }
    let raw = [
        frame.flush_us,
        frame.layout_us,
        frame.paint_us,
        frame.gpu_submit_us,
        frame.present_us,
    ];
    let mut pcts = [0.0f32; 5];
    let mut sum = 0.0f32;
    for (i, &us) in raw.iter().enumerate() {
        if us > 0 {
            let p = ((us as f32 / scale_us as f32) * 100.0).clamp(1.0, 100.0);
            pcts[i] = p;
            sum += p;
        }
    }
    if sum > 100.0 {
        let factor = 100.0 / sum;
        for p in &mut pcts {
            *p *= factor;
        }
    }
    pcts
}

fn frame_waterfall_row<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    frame: &FrameTimingSample,
    scale_us: u32,
    selected: bool,
) -> impl View + use<P> {
    let idx = frame.frame_index;
    let dropped = frame.is_dropped();
    let slow_120 = !dropped && frame.total_us > FRAME_BUDGET_120FPS_US;
    let total_str = format_us(frame.total_us);
    let [f_pct, l_pct, p_pct, g_pct, pr_pct] = normalized_segments(frame, scale_us);

    Node::new()
        .test_id(format!("nv-dt-frame-{idx}"))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(6.0, 3.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(if selected {
                    p.accent
                } else if dropped {
                    p.error
                } else {
                    ColorRgba::TRANSPARENT
                })
                .bg(if selected {
                    p.bg_selected
                } else if dropped {
                    p.error_bg
                } else {
                    p.bg_elevated
                })
        })
        .on_press(move |_| state.selected_frame.set(Some(idx)))
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .width_px(56.0)
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(p.text_muted)
                })
                .child(Text(format!("F#{idx}"))),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_row()
                        .flex_grow(1.0)
                        .height_px(10.0)
                        .border_radius(3.0)
                        .overflow(Overflow::Hidden)
                        .bg(p.bg)
                })
                .child(Show::new(f_pct > 0.0, move || {
                    Node::new().style(TypedStyle::new().width_pct(f_pct).height_px(10.0).bg(COLOR_FLUSH))
                }))
                .child(Show::new(l_pct > 0.0, move || {
                    Node::new().style(TypedStyle::new().width_pct(l_pct).height_px(10.0).bg(COLOR_LAYOUT))
                }))
                .child(Show::new(p_pct > 0.0, move || {
                    Node::new().style(TypedStyle::new().width_pct(p_pct).height_px(10.0).bg(COLOR_PAINT))
                }))
                .child(Show::new(g_pct > 0.0, move || {
                    Node::new().style(TypedStyle::new().width_pct(g_pct).height_px(10.0).bg(COLOR_GPU))
                }))
                .child(Show::new(pr_pct > 0.0, move || {
                    Node::new().style(TypedStyle::new().width_pct(pr_pct).height_px(10.0).bg(COLOR_PRESENT))
                })),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .width_px(64.0)
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .font_weight(600)
                        .text_color(if dropped {
                            p.error
                        } else if slow_120 {
                            p.warn
                        } else {
                            p.edited
                        })
                })
                .child(Text(total_str)),
        )
}

fn frame_detail_strip<P: Fn() -> DevToolsPalette + Copy + 'static>(
    frame: &FrameTimingSample,
    pal: P,
) -> impl View + use<P> {
    let summary = format!(
        "Frame #{} · Total {}  |  Flush {} · Layout {} · Paint {} · GPU {} · Present {}",
        frame.frame_index,
        format_us(frame.total_us),
        format_us(frame.flush_us),
        format_us(frame.layout_us),
        format_us(frame.paint_us),
        format_us(frame.gpu_submit_us),
        format_us(frame.present_us),
    );
    Node::new()
        .test_id("nv-dt-frame-detail")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .padding_xy(8.0, 5.0)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_elevated)
                .font_family(MONO_FONT)
                .font_size(10.0)
                .text_color(p.text)
        })
        .child(Text(summary))
}
