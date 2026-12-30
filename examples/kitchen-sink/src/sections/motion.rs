//! Section 6: Motion, Graphics & Resilience — interactive `SpringSpec` (`snappy`/`gentle`/
//! `bouncy`/`stiff`) + `TransitionSpec` respecting `ReducedMotion`, the animation system card
//! (`Presence`, shared elements, keyframes, `MotionValue` + `Timeline`), live `Canvas` (`NV_DRAW1`)
//! sparkline & bar chart, and live `UiErrorBoundary` subtree error catch + Retry recovery.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_canvas::{Canvas, DrawList};
use nativeview_motion::{
    write_transitions, EasingCurve, MotionClock, MotionKey, MotionPreference, TransitionSpec,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    throw_ui_error, use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ErrorBoundary as UiErrorBoundary, ErrorBoundaryReset, ErrorFallback, UiErrorReport,
};
use nativeview_view::{
    component, table_effect, use_node_rect, use_node_ref, view, AnyView, AriaProps, View,
};

use crate::i18n_copy::copy;
use crate::sections::angular_drag_card::AngularDragCard;
use crate::sections::animation_card::AnimationCard;
use crate::sections::dial_card::DialCard;
use crate::sections::effects::{
    CornerShapeCard, FiltersCard, GlassCard, LottieCard, ParticlesCard, Transform3DCard,
};
use crate::sections::hero_zoom_card::HeroZoomCard;
use crate::sections::camera::CameraShowcaseCard;
use crate::sections::{responsive_two_col, responsive_two_col_cell, DemoStage, SectionHeader};
use crate::shell::AppHandle;
use crate::state::use_reduced_motion;
use crate::state::SpringPreset;

const SPARKLINE_A: [f32; 16] = [
    18.0, 24.0, 21.0, 34.0, 42.0, 38.0, 56.0, 61.0, 52.0, 68.0, 74.0, 65.0, 79.0, 86.0, 81.0, 94.0,
];
const SPARKLINE_B: [f32; 16] = [
    64.0, 58.0, 62.0, 49.0, 55.0, 72.0, 68.0, 77.0, 84.0, 71.0, 66.0, 80.0, 88.0, 74.0, 91.0, 89.0,
];

fn sample_spring_curve(preset: SpringPreset, reduced_motion: bool) -> (f32, f32, f32) {
    let pref = MotionPreference::from_reduced_motion(reduced_motion);
    let mut clock = MotionClock::with_preference(pref);
    const DEMO: MotionKey = MotionKey::named("demo");
    clock.animate_spring(DEMO, preset.spec(), 0.0, 100.0);
    clock.tick(0.08);
    let t80 = clock.value(&DEMO).unwrap_or(100.0);
    clock.tick(0.12);
    let t200 = clock.value(&DEMO).unwrap_or(100.0);
    clock.tick(0.30);
    let t500 = clock.value(&DEMO).unwrap_or(100.0);
    (t80, t200, t500)
}

fn transition_ms_for(preset: SpringPreset, reduced_motion: bool) -> u32 {
    if reduced_motion {
        0
    } else {
        match preset {
            SpringPreset::Snappy => 180,
            SpringPreset::Gentle => 380,
            SpringPreset::Bouncy => 280,
            SpringPreset::Stiff => 120,
        }
    }
}

fn build_canvas_draw_list(
    bar_mode: bool,
    alt_series: bool,
    size: (f32, f32),
    accent: ColorRgba,
    success: ColorRgba,
    bg: ColorRgba,
    grid: ColorRgba,
) -> DrawList {
    let w = size.0.max(160.0);
    let h = size.1.max(80.0);
    let samples = if alt_series { &SPARKLINE_B } else { &SPARKLINE_A };
    let mut dl = DrawList::with_capacity(24);
    if bar_mode {
        dl.clear(bg);
        for line in 1..4 {
            let y = h * (line as f32 / 4.0);
            dl.stroke_line(8.0, y, w - 8.0, y, 1.0, grid);
        }
        let n = samples.len() as f32;
        let pad_x = 10.0;
        let gap = 5.0;
        let bar_w = (((w - pad_x * 2.0) - gap * (n - 1.0)) / n).max(4.0);
        let max_bar_h = (h - 20.0).max(16.0);
        let baseline = h - 8.0;
        for (i, &val) in samples.iter().enumerate() {
            let x = pad_x + i as f32 * (bar_w + gap);
            let bar_h = (val / 100.0 * max_bar_h).max(4.0);
            let y = baseline - bar_h;
            let color = if i % 2 == 0 { accent } else { success };
            dl.fill_rounded_rect(x, y, bar_w, bar_h, 3.0, color);
        }
    } else {
        dl.sparkline(samples, w, h, accent, bg);
        let end_y = h - (samples[15] / 100.0 * (h - 12.0));
        dl.fill_circle((w - 10.0).max(12.0), end_y.clamp(6.0, h - 6.0), 4.0, success);
    }
    dl.finish()
}

#[component]
pub fn MotionSection(handle: AppHandle) -> impl View {
    let bar_mode = LocalSignal::new(false);
    let alt_series = LocalSignal::new(false);
    let canvas_ref = use_node_ref();
    let canvas_rect = use_node_rect(canvas_ref);
    let armed_error = LocalSignal::new(false);
    let recovery_count = LocalSignal::new(0u32);

    let pseudo = move || handle.read_state().pseudo_locale;

    let custom_fallback =
        ErrorFallback::new(move |report: UiErrorReport, reset: ErrorBoundaryReset| {
            let loc_text = report
                .source_location
                .clone()
                .unwrap_or_else(|| "unknown location".to_owned());
            ErrorFallbackCard::builder()
                .report_msg(report.message)
                .loc_text(loc_text)
                .reset_count(report.reset_count)
                .armed_error(armed_error)
                .reset(reset)
                .build()
        });

    view! {
        Node(
            test_id: "section-motion",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Motion, Graphics & Resilience", pseudo()),
                subtitle: move || copy(
                    "SpringSpec physics presets + TransitionSpec respecting ReducedMotion, Canvas draw-list charts, and isolated UiErrorBoundary recovery.",
                    pseudo(),
                ),
                tag: "4 Engine Systems",
            )

            // Lottie vector animations (nv.lottie): JSON playback, scrubbing, trim paths & poster frame
            LottieCard(handle: handle)

            // Particle emitter (nv.particles): confetti bursts, sparkles, coins, stream & pass-through
            ParticlesCard(handle: handle)

            // Single-pointer angular drag, rotary dial, and inertial spinner showcase
            AngularDragCard(handle: handle)

            // Liquid Glass material primitive, ChromeMaterial, and merging pills
            GlassCard(handle: handle)

            // 3D transforms: perspective card flip, backface culling, and tilt preview
            Transform3DCard(handle: handle)

            // Hero shared-element & native iOS 18+ / Android / Web View Transitions zoom gallery
            HeroZoomCard(handle: handle)

            // filter / backdrop-filter lists: toggles, glass, scrubbing
            FiltersCard(handle: handle)

            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                // SpringSpec & TransitionSpec Stage
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    DemoStage(
                        test_id: "ks-motion-card",
                        title: move || Some(copy("SpringSpec & TransitionSpec", pseudo())),
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(6.0),
                        ) {
                            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                                for preset_sig in SpringPreset::ALL key |p| p.id() {
                                    Button(
                                        test_id: format!("ks-spring-{}", preset_sig.peek().id()),
                                        variant: move || {
                                            if handle.read_state().spring_preset == preset_sig.peek() {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Outline
                                            }
                                        },
                                        size: ButtonSize::Sm,
                                        on_press: move |()| {
                                            let preset = preset_sig.peek();
                                            handle.update(|st| st.spring_preset = preset);
                                        },
                                    ) {
                                        Text(preset_sig.peek().label())
                                    }
                                }
                            }
                            Badge(
                                label: move || {
                                    let st = handle.read_state();
                                    if use_reduced_motion() {
                                        "Reduced Motion (0ms)".to_owned()
                                    } else {
                                        format!("{}ms", transition_ms_for(st.spring_preset, false))
                                    }
                                },
                                variant: move || {
                                    if use_reduced_motion() {
                                        BadgeVariant::Warning
                                    } else {
                                        BadgeVariant::Accent
                                    }
                                },
                            )
                        }

                        Text(
                            move || {
                                let st = handle.read_state();
                                let spec = st.spring_preset.spec();
                                let (t80, t200, t500) =
                                    sample_spring_curve(st.spring_preset, use_reduced_motion());
                                format!(
                                    "k={:.0}, c={:.0}, m={:.1} · 80ms={t80:.1}% · 200ms={t200:.1}% · 500ms={t500:.1}%",
                                    spec.stiffness, spec.damping, spec.mass
                                )
                            },
                            test_id: "ks-spring-metrics",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.tertiary)
                            },
                        )

                        Node(style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .padding(8.0)
                                .radius(10.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.subtle)
                        }) {
                            Node(
                                test_id: "ks-motion-pill",
                                style: move || {
                                    let theme = use_theme();
                                    let toggled = handle.read_state().motion_toggled;
                                    TypedStyle::new()
                                        .width_pct(if toggled { 100.0 } else { 42.0 })
                                        .padding_xy(14.0, 10.0)
                                        .radius(if toggled { 14.0 } else { 8.0 })
                                        .bg(if toggled {
                                            theme.status.accent.solid
                                        } else {
                                            theme.surface.subtle
                                        })
                                        .border(
                                            1.0,
                                            if toggled {
                                                theme.status.accent.text
                                            } else {
                                                theme.border.default
                                            },
                                        )
                                },
                                with: table_effect(
                                    move || {
                                        let st = handle.read_state();
                                        transition_ms_for(st.spring_preset, use_reduced_motion())
                                    },
                                    |tx, node, &ms| {
                                        let specs = [TransitionSpec::all(ms)
                                            .easing(EasingCurve::EaseOut)
                                            .reduced_motion_instant(true)];
                                        write_transitions(tx, node, &specs);
                                    },
                                ),
                            ) {
                                Text(
                                    move || {
                                        if handle.read_state().motion_toggled {
                                            "Expanded Target State"
                                        } else {
                                            "Compact Rest State"
                                        }
                                    },
                                    style: move || {
                                        let theme = use_theme();
                                        let toggled = handle.read_state().motion_toggled;
                                        TypedStyle::new()
                                            .font_size(theme.typography.ui.size)
                                            .line_height_ratio(theme.typography.ui.line_height)
                                            .font_weight(700)
                                            .color(if toggled {
                                                theme.status.accent.on_solid
                                            } else {
                                                theme.text.primary
                                            })
                                    },
                                )
                            }
                        }

                        Button(
                            test_id: "ks-motion-toggle",
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                handle.update(|st| st.motion_toggled = !st.motion_toggled);
                            },
                        ) {
                            Text(move || copy("Animate State Toggle", pseudo()))
                        }
                    }
                }

                // Responsive DrawList Canvas Stage
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    DemoStage(
                        test_id: "ks-canvas-card",
                        title: move || Some(copy("Canvas (DrawList)", pseudo())),
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(6.0),
                        ) {
                            Text(
                                "Responsive vector draw list rescaling to container width.",
                                class: "text-xs text-muted-foreground",
                            )
                            Badge(
                                label: move || {
                                    if bar_mode.get() { "Bar Chart" } else { "Sparkline" }
                                },
                                variant: BadgeVariant::Success,
                            )
                        }

                        Node(
                            test_id: "ks-draw1-canvas",
                            node_ref: canvas_ref,
                            aria: AriaProps::new()
                                .role(AriaRole::Image)
                                .label("Live DrawList telemetry visualization"),
                            with: table_effect(
                                move || {
                                    let theme = use_theme();
                                    let (cw, ch) = canvas_rect
                                        .get()
                                        .filter(|r| r.width > 0.0 && r.height > 0.0)
                                        .map_or((320.0, 100.0), |r| (r.width, r.height));
                                    (
                                        bar_mode.get(),
                                        alt_series.get(),
                                        cw.to_bits(),
                                        ch.to_bits(),
                                        theme.status.accent.text,
                                        theme.status.success.text,
                                        theme.surface.base,
                                        theme.border.default,
                                    )
                                },
                                |tx, node, &(bar, alt, cw_bits, ch_bits, accent, success, bg, grid)| {
                                    let dl = build_canvas_draw_list(
                                        bar,
                                        alt,
                                        (f32::from_bits(cw_bits), f32::from_bits(ch_bits)),
                                        accent,
                                        success,
                                        bg,
                                        grid,
                                    );
                                    tx.edit::<Canvas>(node).draw_list_ephemeral(&dl);
                                },
                            ),
                            style: TypedStyle::new().width_pct(100.0).height_px(100.0).radius(8.0),
                        )

                        Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                            Button(
                                test_id: "ks-canvas-mode",
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Sm,
                                on_press: move |()| bar_mode.set(!bar_mode.peek()),
                            ) {
                                Text(move || {
                                    if bar_mode.get() {
                                        "Switch to Sparkline"
                                    } else {
                                        "Switch to Bar Chart"
                                    }
                                })
                            }
                            Button(
                                test_id: "ks-canvas-dataset",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| alt_series.set(!alt_series.peek()),
                            ) {
                                Text(move || copy("Swap Dataset", pseudo()))
                            }
                        }
                    }
                }
            }

            // Dials gliding to a changed value
            DialCard(handle: handle)

            // Presence, shared elements, keyframes, MotionValues & Timeline
            AnimationCard(handle: handle)

            // Corner radius / corner shape / corner curve transitions
            CornerShapeCard(handle: handle)

            // Live Camera Preview, Photo Capture & Video Recording Showcase
            CameraShowcaseCard()

            // Live UiErrorBoundary Resilience Demo
            DemoStage(
                test_id: "ks-error-boundary-card",
                title: move || Some(copy("UiErrorBoundary Subtree Isolation", pseudo())),
                description: "Triggering a render error inside the isolated subtree catches UiErrorReport with source location while keeping the rest of the gallery live.",
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                ) {
                    Text(
                        "Error boundary resets cleanly without unmounting sibling stages.",
                        class: "text-xs text-muted-foreground",
                    )
                    Badge(
                        label: move || format!("Recoveries: {}", recovery_count.get()),
                        variant: BadgeVariant::Neutral,
                    )
                }

                UiErrorBoundary(
                    test_id: "ks-error-boundary",
                    fallback: custom_fallback,
                    on_reset: move |count: u32| {
                        recovery_count.set(count);
                    },
                ) {
                    IsolatedWidgetSubtree(armed_error: armed_error)
                }
            }
        }
    }
}

#[component]
fn IsolatedWidgetSubtree(armed_error: LocalSignal<bool>) -> impl View {
    if armed_error.peek() {
        throw_ui_error("Simulated render failure inside isolated Kitchen Sink subtree");
        return AnyView::empty();
    }

    AnyView::new(view! {
        Node(
            test_id: "ks-error-subtree-healthy",
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0)
                    .padding(12.0)
                    .radius(8.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.border.subtle)
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(8.0)
                    .min_width_px(0.0),
            ) {
                Badge(label: "Healthy", variant: BadgeVariant::Success)
                Text(
                    "Protected subtree is mounted and operational.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .color(theme.text.primary)
                    },
                )
            }
            Button(
                test_id: "ks-trigger-error",
                variant: ButtonVariant::Destructive,
                size: ButtonSize::Sm,
                on_press: move |()| {
                    armed_error.set(true);
                    throw_ui_error("Simulated render failure inside isolated Kitchen Sink subtree");
                },
            ) {
                Text("Trigger Subtree Error")
            }
        }
    })
}

#[component]
fn ErrorFallbackCard(
    report_msg: String,
    loc_text: String,
    reset_count: u32,
    armed_error: LocalSignal<bool>,
    reset: ErrorBoundaryReset,
) -> impl View {
    view! {
        Node(
            test_id: "ks-error-boundary-fallback",
            aria: AriaProps::new()
                .role(AriaRole::Alert)
                .live(AriaLive::Assertive),
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(8.0)
                    .padding(14.0)
                    .radius(10.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.status.danger.text)
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(8.0),
            ) {
                Badge(label: "Subtree Error Caught", variant: BadgeVariant::Danger)
                Text(
                    report_msg,
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .font_weight(700)
                            .color(theme.status.danger.text)
                    },
                )
            }
            Text(
                format!("Origin: {loc_text} (previous resets: {reset_count})"),
                test_id: "ks-error-source-location",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .color(theme.text.tertiary)
                },
            )
            Text(
                "Sibling controls and the rest of Kitchen Sink remain completely unaffected.",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .color(theme.text.primary)
                },
            )
            Node(style: TypedStyle::new().flex_row().gap(8.0)) {
                Button(
                    test_id: "ks-error-boundary-retry",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        armed_error.set(false);
                        reset.reset();
                    },
                ) {
                    Text("Retry")
                }
            }
        }
    }
}
