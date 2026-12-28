//! Animation scrubber, playback speed controls, and recomposition flush timeline pane.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{
    ActiveAnimationInfo, FlushTraceWire, TimelineSnapshot, TreeSnapshot,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};
use nativeview_view::{IntoAnyView, Match, Node, Show, Text, View};

use crate::MONO_FONT;
use crate::palette::DevToolsPalette;
use crate::perf::PerfMemorySnapshot;
use crate::perf::memory::memory_section_view;
use crate::perf::waterfall::waterfall_section_view;
use crate::state::DevToolsState;

const SPEED_PRESETS: [(&str, f32); 5] = [
    ("0.1×", 0.1),
    ("0.25×", 0.25),
    ("0.5×", 0.5),
    ("1×", 1.0),
    ("2×", 2.0),
];

/// Renders the animation scrubber, time-scale controls, and recomposition flush timeline tab.
pub(crate) fn timeline_pane_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_tl = state.clone();
    Node::new()
        .test_id("nv-devtools-timeline-pane")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis_px(0.0)
                .min_height_px(0.0)
                .overflow_x(Overflow::Hidden)
                .overflow_y(Overflow::Auto)
                .padding(8.0)
                .gap(8.0)
                .bg(p.bg)
        })
        .child(Match::new(
            move || {
                (
                    s_tl.timeline.get(),
                    s_tl.perf.get(),
                    s_tl.selected_frame.get(),
                    s_tl.tree.get(),
                )
            },
            move |(tl, perf, sel_frame, tree): &(
                TimelineSnapshot,
                PerfMemorySnapshot,
                Option<u64>,
                Option<TreeSnapshot>,
            )| {
                timeline_body_view(
                    state.clone(),
                    pal,
                    tl.clone(),
                    perf.clone(),
                    *sel_frame,
                    tree.clone(),
                )
                .into_any_view()
            },
        ))
}

fn timeline_body_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    tl: TimelineSnapshot,
    perf: PerfMemorySnapshot,
    selected_frame: Option<u64>,
    tree: Option<TreeSnapshot>,
) -> impl View + use<P> {
    let tc = tl.time_control;
    let s_pause = state.clone();
    let s_step16 = state.clone();
    let s_step50 = state.clone();

    let mut controls = Node::new()
        .test_id("nv-dt-time-controls")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(5.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .test_id("nv-dt-time-pause")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(8.0, 3.0)
                        .border_radius(5.0)
                        .border_width(1.0)
                        .border_color(if tc.paused { p.accent } else { p.border })
                        .bg(if tc.paused { p.accent } else { p.bg_elevated })
                        .font_size(11.0)
                        .font_weight(600)
                        .text_color(if tc.paused { p.accent_fg } else { p.text })
                })
                .on_press(move |_| s_pause.set_time_control(Some(!tc.paused), None, None))
                .child(Text(if tc.paused { "Resume" } else { "Pause" })),
        );

    for (label, scale) in SPEED_PRESETS {
        let active = (tc.time_scale - scale).abs() < 0.02;
        let s_sc = state.clone();
        controls = controls.child(
            Node::new()
                .test_id(format!("nv-dt-speed-{label}"))
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(6.0, 3.0)
                        .border_radius(4.0)
                        .border_width(1.0)
                        .border_color(if active { p.accent } else { p.border })
                        .bg(if active { p.accent } else { p.bg_elevated })
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .font_weight(if active { 600 } else { 500 })
                        .text_color(if active { p.accent_fg } else { p.text })
                })
                .on_press(move |_| s_sc.set_time_control(None, Some(scale), None))
                .child(Text(label)),
        );
    }

    controls = controls
        .child(
            Node::new()
                .test_id("nv-dt-step-16")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(6.0, 3.0)
                        .border_radius(4.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.bg_elevated)
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(p.text)
                })
                .on_press(move |_| s_step16.set_time_control(Some(true), None, Some(16.67)))
                .child(Text("+16ms")),
        )
        .child(
            Node::new()
                .test_id("nv-dt-step-50")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(6.0, 3.0)
                        .border_radius(4.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.bg_elevated)
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(p.text)
                })
                .on_press(move |_| s_step50.set_time_control(Some(true), None, Some(50.0)))
                .child(Text("+50ms")),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(p.text_muted)
                })
                .child(Text(format!("t={:.1}ms", tc.elapsed_ms.raw()))),
        );

    let mut anim_card = Node::new()
        .test_id("nv-dt-animations")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(5.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(700)
                        .text_color(p.text_muted)
                })
                .child(Text(format!("Active Animations ({})", tl.animations.len()))),
        );

    if tl.animations.is_empty() {
        anim_card = anim_card.child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().font_size(11.0).text_color(p.text_muted)
                })
                .child(Text("No active motion tracks reported. Use Pause / speed / +16ms to scrub animations.")),
        );
    } else {
        for anim in &tl.animations {
            anim_card = anim_card.child(anim_row_view(state.clone(), pal, anim));
        }
    }

    let mut flushes_card = Node::new()
        .test_id("nv-dt-timeline-flushes")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(700)
                        .text_color(p.text_muted)
                })
                .child(Text(format!(
                    "Recomposition Flame ({} flushes)",
                    tl.flushes.len()
                ))),
        );

    let max_us = tl
        .flushes
        .iter()
        .map(|f| f.duration_us.raw())
        .max()
        .unwrap_or(1)
        .max(1);
    for flush in tl.flushes.iter().rev().take(20) {
        flushes_card = flushes_card.child(flame_bar_row(pal, flush, max_us));
    }

    Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0))
        .child(waterfall_section_view(
            state.clone(),
            pal,
            &perf,
            selected_frame,
        ))
        .child(memory_section_view(
            state,
            pal,
            perf.atlas.as_ref(),
            tree.as_ref(),
        ))
        .child(controls)
        .child(anim_card)
        .child(flushes_card)
}

fn anim_row_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    anim: &ActiveAnimationInfo,
) -> impl View + use<P> {
    let pct = (anim.progress.clamp(0.0, 1.0) * 100.0).max(2.0);
    let label = anim.label.clone();
    let vals = format!(
        "{:.2} → {:.2} ({:.0}%)",
        anim.current_value, anim.target_value, pct
    );
    let nid = anim.node_id.raw();

    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding(6.0)
                .border_radius(5.0)
                .bg(p.bg_elevated)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .font_weight(600)
                                .text_color(p.text)
                        })
                        .child(Text(label)),
                )
                .child(Show::new(nid != 0, move || {
                    let s = state.clone();
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .text_color(p.accent)
                        })
                        .on_press(move |_| s.jump_to_node(nid))
                        .child(Text(format!("#{nid}")))
                }))
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .text_color(p.text_muted)
                        })
                        .child(Text(vals)),
                ),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(6.0)
                        .border_radius(3.0)
                        .bg(p.bg)
                })
                .child(Node::new().style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .width_pct(pct)
                        .height_px(6.0)
                        .border_radius(3.0)
                        .bg(p.accent)
                })),
        )
}

fn flame_bar_row<P: Fn() -> DevToolsPalette + Copy + 'static>(
    pal: P,
    flush: &FlushTraceWire,
    max_us: u32,
) -> impl View + use<P> {
    let width_pct = ((flush.duration_us.raw() as f32 / max_us as f32) * 100.0).clamp(6.0, 100.0);
    let label = format!(
        "Flush #{} · {} eff · {} µs",
        flush.seq, flush.effects_run, flush.duration_us
    );
    let cycle = flush.cycle_detected;

    Node::new()
        .style(TypedStyle::new().flex_col().gap(2.0))
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(if cycle { p.error } else { p.text_muted })
                })
                .child(Text(label)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(6.0)
                        .border_radius(3.0)
                        .bg(p.bg)
                })
                .child(Node::new().style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .width_pct(width_pct)
                        .height_px(6.0)
                        .border_radius(3.0)
                        .bg(if cycle { p.error } else { p.edited })
                })),
        )
}
