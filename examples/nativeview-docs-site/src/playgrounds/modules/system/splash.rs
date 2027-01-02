//! `module-splash`: holds a launch screen via `SplashHandle` + `MemorySplash` with deferred
//! settling, inspects live `SplashMetrics`, animates `Fade` and `ScaleFade` exits via
//! `MotionValue` (honoring `ReducedMotion`), and supports mid-flight `Replay`.

use nativeview_docs::{DemoPanel, demo_choice};


// region: demo
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_interop::traits::ReducedMotion;
use nativeview_interop::traits::reactive::use_trait;
use nativeview_motion::value::{use_motion_value, with_timing};
use nativeview_motion::{EasingCurve, NodeMotionExt};
use nativeview_reactive::{
    LocalSignal, SharedSignal, create_effect, on_cleanup, untrack, use_shared_signal,
};
use nativeview_splash::{
    MemorySplash, SplashBackend, SplashExit, SplashExitKind, SplashHandle, SplashMetrics,
    SplashState,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme, with_alpha};
use nativeview_view::{AriaProps, Node, View, component, view};

const PREVIEW_METRICS: SplashMetrics = SplashMetrics {
    visible: true,
    has_icon_rect: true,
    icon_x: 128.0,
    icon_y: 52.0,
    icon_width: 44.0,
    icon_height: 44.0,
    viewport_width: 300.0,
    viewport_height: 156.0,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExitChoice {
    Fade,
    ScaleFade,
    Instant,
}

impl ExitChoice {
    fn to_exit(self) -> SplashExit {
        match self {
            Self::Fade => SplashExit::fade(280),
            Self::ScaleFade => SplashExit::scale_fade(320, 1.18),
            Self::Instant => SplashExit::instant(),
        }
    }
}

fn format_exit(exit: SplashExit) -> String {
    match exit.kind {
        SplashExitKind::Instant => "Instant · 0 ms".to_owned(),
        SplashExitKind::Fade => format!("Fade · {} ms", exit.duration_ms),
        SplashExitKind::ScaleFade => format!(
            "Scale + fade · {} ms · {:.2}×",
            exit.duration_ms,
            exit.scale_x1000 as f32 / 1000.0
        ),
    }
}

#[component]
pub fn LaunchHandoffPreview(choice: LocalSignal<ExitChoice>) -> impl View {
    let mem = Arc::new(MemorySplash::with_metrics(PREVIEW_METRICS).with_deferred_settling(true));
    let handle = SplashHandle::new(Arc::clone(&mem) as Arc<dyn SplashBackend>);
    let _ = handle.prevent_auto_hide();
    let metrics = handle.metrics().unwrap_or(PREVIEW_METRICS);
    let icon_size = metrics.icon_width.max(40.0);

    let phase = LocalSignal::new(SplashState::Visible);
    let last_exit = LocalSignal::new(None::<SplashExit>);
    let overlay_opacity = use_motion_value(1.0_f32);
    let overlay_scale = use_motion_value(1.0_f32);

    let active_gen = Arc::new(AtomicU32::new(0));
    let settled_reply = SharedSignal::new(None::<u32>);
    let settled = use_shared_signal(&settled_reply);

    let mem_settle = Arc::clone(&mem);
    let gen_settle = Arc::clone(&active_gen);
    create_effect(move || {
        let Some(done_gen) = settled.get() else {
            return;
        };
        if done_gen != gen_settle.load(Ordering::Acquire) {
            return;
        }
        mem_settle.finish_hide();
        phase.set(mem_settle.state().unwrap_or(SplashState::Hidden));
    });

    let gen_cleanup = Arc::clone(&active_gen);
    on_cleanup(move || {
        gen_cleanup.fetch_add(1, Ordering::AcqRel);
    });

    let mem_hide = Arc::clone(&mem);
    let gen_hide = Arc::clone(&active_gen);
    let settled_send = settled_reply.clone();
    let finish_launch = move |()| {
        if phase.peek() != SplashState::Visible {
            return;
        }
        let reduced = untrack(use_trait::<ReducedMotion>);
        let exit = if reduced {
            SplashExit::instant()
        } else {
            choice.peek().to_exit()
        };
        let splash = SplashHandle::new(Arc::clone(&mem_hide) as Arc<dyn SplashBackend>);
        if splash.hide(exit).is_err() {
            return;
        }
        last_exit.set(mem_hide.last_exit());
        let next_gen = gen_hide.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let state = splash.state().unwrap_or(SplashState::Hidden);
        phase.set(state);
        if state == SplashState::Hidden {
            overlay_opacity.set(0.0);
            overlay_scale.set(1.0);
            return;
        }
        if exit.kind == SplashExitKind::ScaleFade {
            let target_scale = exit.scale_x1000 as f32 / 1000.0;
            overlay_scale.animate(with_timing(target_scale, exit.duration_ms, EasingCurve::EaseOut));
        }
        let gen_cb = Arc::clone(&gen_hide);
        let sink = settled_send.clone();
        overlay_opacity.animate_with_on_complete(
            with_timing(0.0, exit.duration_ms, EasingCurve::EaseOut),
            move |finished| {
                if finished && gen_cb.load(Ordering::Acquire) == next_gen {
                    sink.update_if(|slot| {
                        if slot.is_none_or(|prev| prev <= next_gen) {
                            *slot = Some(next_gen);
                            true
                        } else {
                            false
                        }
                    });
                }
            },
        );
    };

    let mem_replay = Arc::clone(&mem);
    let gen_replay = Arc::clone(&active_gen);
    let replay = move |()| {
        gen_replay.fetch_add(1, Ordering::AcqRel);
        overlay_opacity.set(1.0);
        overlay_scale.set(1.0);
        mem_replay.reset();
        let splash = SplashHandle::new(Arc::clone(&mem_replay) as Arc<dyn SplashBackend>);
        let _ = splash.prevent_auto_hide();
        last_exit.set(None);
        phase.set(SplashState::Visible);
    };

    view! {
        Node(style: TypedStyle::col().width_px(300.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "splash-frame",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_px(156.0)
                        .radius(14.0)
                        .overflow_clip()
                        .position_relative()
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                },
            ) {
                Node(
                    test_id: "splash-content",
                    style: TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(16.0)
                        .justify_content(FlexJustify::SpaceBetween),
                ) {
                    Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(10.0)) {
                        Node(
                            style: move || TypedStyle::row()
                                .width_px(28.0)
                                .height_px(28.0)
                                .radius(8.0)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .background(use_theme().status.accent.solid),
                        ) {
                            Text("NV", style: move || TypedStyle::new().font_size(11.0).font_weight(700).color(use_theme().status.accent.on_solid))
                        }
                        Text(
                            "Workspace ready",
                            style: move || TypedStyle::new().font_size(15.0).font_weight(600).color(use_theme().text.primary),
                        )
                    }
                    Node(style: TypedStyle::col().gap(2.0)) {
                        Text(
                            "Last handoff",
                            style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(use_theme().text.secondary),
                        )
                        Text(
                            move || match last_exit.get() {
                                Some(ex) => format_exit(ex),
                                None => "First frame painted".to_owned(),
                            },
                            test_id: "splash-exit-summary",
                            style: move || TypedStyle::new().font_size(12.5).tabular_nums().color(use_theme().text.primary),
                        )
                    }
                }

                {nativeview_view::Show::new(
                    move || phase.get() != SplashState::Hidden,
                    move || {
                        Node::new()
                            .test_id("splash-overlay")
                            .style(move || {
                                TypedStyle::col()
                                    .position_absolute()
                                    .inset_top_px(0.0)
                                    .inset_right_px(0.0)
                                    .inset_bottom_px(0.0)
                                    .inset_left_px(0.0)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::Center)
                                    .gap(8.0)
                                    .background(use_theme().status.accent.solid)
                            })
                            .motion_opacity(overlay_opacity)
                            .motion_scale(overlay_scale)
                            .child(view! {
                                Node(
                                    style: move || TypedStyle::row()
                                        .width_px(icon_size)
                                        .height_px(icon_size)
                                        .radius(12.0)
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::Center)
                                        .background(with_alpha(use_theme().status.accent.on_solid, 52)),
                                ) {
                                    Text("NV", style: move || TypedStyle::new().font_size(16.0).font_weight(700).color(use_theme().status.accent.on_solid))
                                }
                            })
                            .child(view! {
                                Text(
                                    move || {
                                        let reduced = use_trait::<ReducedMotion>();
                                        let ex = if reduced { SplashExit::instant() } else { choice.get().to_exit() };
                                        format!(
                                            "Holding ({}×{}) · {}",
                                            metrics.icon_width as u32,
                                            metrics.icon_height as u32,
                                            format_exit(ex),
                                        )
                                    },
                                    test_id: "splash-metrics-label",
                                    style: move || TypedStyle::new()
                                        .font_size(12.0)
                                        .tabular_nums()
                                        .color(use_theme().status.accent.on_solid),
                                )
                            })
                    },
                )}
            }

            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0).flex_wrap(FlexWrap::Wrap)) {
                Text(
                    move || match phase.get() {
                        SplashState::Visible => "State: Visible (held)",
                        SplashState::Hiding => "State: Hiding",
                        SplashState::Hidden => "State: Hidden",
                    },
                    test_id: "splash-state",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || TypedStyle::new().font_size(13.0).color(use_theme().text.secondary),
                )
                Node(style: TypedStyle::row().gap(8.0)) {
                    Button(
                        label: "Mark ready",
                        test_id: "splash-ready",
                        size: ButtonSize::Sm,
                        disabled: move || phase.get() != SplashState::Visible,
                        on_press: finish_launch,
                    )
                    Button(
                        label: "Replay",
                        test_id: "splash-replay",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        disabled: move || phase.get() == SplashState::Visible,
                        on_press: replay,
                    )
                }
            }
        }
    }
}
// endregion: demo

const EXITS: [(ExitChoice, &str, &str); 3] = [
    (ExitChoice::Fade, "fade", "Fade"),
    (ExitChoice::ScaleFade, "scale-fade", "Scale + fade"),
    (ExitChoice::Instant, "instant", "Instant"),
];

/// The file whose region `demo` the page shows.
pub(super) const FILE: &str = file!();

#[component]
pub fn ModuleSplashDemo() -> impl View {
    let choice = LocalSignal::new(ExitChoice::Fade);
    DemoPanel::new("pg-mod-splash-root")
        .control(demo_choice(
            "pg-mod-splash-exit",
            "Exit",
            &EXITS,
            move || choice.get(),
            move |c| choice.set(c),
        ))
        .demo(LaunchHandoffPreview::new(choice))
        .build()
}
