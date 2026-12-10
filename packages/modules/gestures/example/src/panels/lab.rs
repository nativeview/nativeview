//! Panel 4: custom and manual recognizers plus the live gesture log.
//!
//! - A `Gesture::manual()` pad the app activates itself once the contacts travelled
//!   [`MANUAL_THRESHOLD_DP`] (or a second contact lands), running together with the registered
//!   `TwoFingerTapRecognizer`.
//! - An `EdgeSwipeRecognizer` strip along the surface's left edge (see [`edge_strip`]).
//! - The last [`LOG_CAPACITY`](crate::state::LOG_CAPACITY) transitions of every recognizer in the
//!   showcase.

use nativeview_abi::{FlexAlign, NvGesturePhase};
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_gestures::{
    CustomEvent, EdgeSwipeRecognizer, GestureStateManager, ScreenEdge, TouchSnapshot, TwoFingerTapRecognizer,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, UserSelect};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, View, view};

use super::chrome::{caption_style, logged, panel, readout_style};
use crate::state::{EdgeState, GestureLog, LOG_CAPACITY, MANUAL_THRESHOLD_DP, PadState};

const SOURCE: &str = "Lab";

/// Width of the edge-swipe strip (dp); the recognizer's start zone is the same width.
pub const EDGE_STRIP_DP: f32 = 18.0;

fn travel(start: [f32; 2], touches: &TouchSnapshot) -> f32 {
    touches.centroid().map_or(0.0, |c| (c[0] - start[0]).hypot(c[1] - start[1]))
}

/// A contact lifted or the OS cancelled it (the snapshot still holds it): the last one ends an
/// active pad and fails a waiting one.
fn release(pad: LocalSignal<PadState>, touches: &TouchSnapshot, manager: &GestureStateManager) {
    let left = touches.touches().len().saturating_sub(1);
    pad.with_mut(|p| p.contacts = left);
    if left == 0 {
        if pad.with_untracked(|p| p.phase == Some(NvGesturePhase::Active)) {
            manager.end();
        } else {
            manager.fail();
        }
    }
}

/// The pad's gestures: the manual threshold recognizer and a two-finger tap, together.
pub fn pad_gesture(pad: LocalSignal<PadState>, log: LocalSignal<GestureLog>) -> Gesture {
    let manual = logged(Gesture::manual(), log, SOURCE, None)
        .on_touches_down(move |touches, manager| {
            let n = touches.touches().len();
            pad.with_mut(|p| {
                p.contacts = n;
                if p.start.is_none() {
                    p.start = touches.centroid();
                }
            });
            if n >= 2 {
                manager.activate();
            }
        })
        .on_touches_move(move |touches, manager| {
            let progress = pad.with_untracked(|p| p.start.map_or(0.0, |s| travel(s, touches)) / MANUAL_THRESHOLD_DP);
            pad.with_mut(|p| p.progress = progress.min(1.0));
            if progress >= 1.0 && pad.with_untracked(|p| p.phase != Some(NvGesturePhase::Active)) {
                manager.activate();
            }
        })
        .on_touches_up(move |touches, manager| release(pad, touches, manager))
        .on_touches_cancel(move |touches, manager| release(pad, touches, manager))
        .on_state(move |e, _| {
            let phase = e.to;
            pad.with_mut(|p| {
                p.phase = Some(phase);
                if e.from != phase && phase == NvGesturePhase::Active {
                    p.activations += 1;
                }
                if matches!(phase, NvGesturePhase::End | NvGesturePhase::Failed | NvGesturePhase::Cancelled) {
                    p.start = None;
                    p.progress = 0.0;
                    p.contacts = 0;
                }
            });
        });
    let two_finger = logged(Gesture::custom(TwoFingerTapRecognizer::KIND), log, SOURCE, Some("TwoFingerTap"))
        .config(|_| TwoFingerTapRecognizer::config(0, 0.0))
        .on_end(move |_| pad.with_mut(|p| p.two_finger_taps += 1));
    Gesture::simultaneous(manual, two_finger)
}

/// The edge strip's gesture: an inward drag that starts at the surface's left edge.
pub fn edge_gesture(edge: LocalSignal<EdgeState>, log: LocalSignal<GestureLog>) -> Gesture<CustomEvent> {
    logged(Gesture::custom(EdgeSwipeRecognizer::KIND), log, SOURCE, Some("EdgeSwipe"))
        .config(|_| EdgeSwipeRecognizer::config(ScreenEdge::LEFT, EDGE_STRIP_DP, 0.0))
        .on_start(move |e| {
            edge.with_mut(|s| {
                s.active = true;
                s.inward_dp = e.payload.f32(1);
            });
        })
        .on_update(move |e| edge.with_mut(|s| s.inward_dp = e.payload.f32(1)))
        .on_end(move |_| edge.with_mut(|s| s.recognized += 1))
        .on_finalize(move |_| {
            edge.with_mut(|s| {
                s.active = false;
                s.inward_dp = 0.0;
            });
        })
}

/// The full-height strip along the surface's left edge carrying [`edge_gesture`].
pub fn edge_strip(edge: LocalSignal<EdgeState>, log: LocalSignal<GestureLog>) -> impl View {
    view! {
        Node(
            test_id: "lab-edge-strip",
            gesture: edge_gesture(edge, log),
            style: move || {
                let t = use_theme();
                let s = edge.get();
                TypedStyle::col()
                    .position_absolute()
                    .inset_left_px(0.0)
                    .inset_top_px(0.0)
                    .inset_bottom_px(0.0)
                    .width_px(EDGE_STRIP_DP + s.inward_dp.min(120.0))
                    .z_index(10)
                    .bg(if s.active { t.status.accent.subtle } else { t.status.accent.subtle.with_alpha(60) })
            },
        ) {}
    }
}

fn log_rows(log: LocalSignal<GestureLog>) -> Vec<AnyView> {
    (0..LOG_CAPACITY)
        .map(|n| {
            AnyView::new(view! {
                Text(
                    move || log.with(|l| l.entries.get(n).map(|e| e.line()).unwrap_or_default()),
                    test_id: format!("lab-log-row-{n}"),
                    style: move || {
                        let t = use_theme();
                        let shown = log.with(|l| l.entries.len() > n);
                        TypedStyle::new()
                            .font_size(11.5)
                            .padding_xy(8.0, 3.0)
                            .radius(6.0)
                            .color(if n == 0 { t.text.primary } else { t.text.secondary })
                            .bg(if n == 0 { t.state.selected } else { t.surface.base })
                            .display(if shown { Display::Flex } else { Display::None })
                    },
                )
            })
        })
        .collect()
}

pub fn lab_panel(log: LocalSignal<GestureLog>, edge: LocalSignal<EdgeState>) -> impl View {
    let pad = LocalSignal::new(PadState::default());
    let rows = log_rows(log);
    let body = AnyView::new(view! {
        Node(style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(
                test_id: "lab-pad",
                gesture: pad_gesture(pad, log),
                style: move || {
                    let t = use_theme();
                    let p = pad.get();
                    let active = p.phase == Some(NvGesturePhase::Active);
                    TypedStyle::col()
                        .user_select(UserSelect::None)
                        .width_pct(100.0)
                        .height_px(96.0)
                        .padding(12.0)
                        .gap(8.0)
                        .justify(nativeview_abi::FlexJustify::Center)
                        .radius(12.0)
                        .border(1.0, if active { t.status.success.border } else { t.border.subtle })
                        .bg(if active { t.status.success.subtle } else { t.surface.sunken })
                },
            ) {
                Text("Manual pad: drag 60 dp or touch with two fingers", style: move || TypedStyle::new().font_size(13.0).font_weight(600).color(use_theme().text.primary))
                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::row().width_pct(100.0).height_px(6.0).radius(3.0).bg(t.border.default)
                    },
                ) {
                    Node(
                        test_id: "lab-pad-meter",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().width_pct(pad.get().progress * 100.0).height_pct(100.0).radius(3.0).bg(t.status.success.solid)
                        },
                    ) {}
                }
            }
            Text(move || pad.get().status(), test_id: "lab-pad-status", style: readout_style)
            Node(style: TypedStyle::row().width_pct(100.0).align(FlexAlign::Center).gap(8.0)) {
                Text(move || format!("Two-finger taps ×{}", pad.get().two_finger_taps), test_id: "lab-two-finger-status", style: move || readout_style().flex_grow(1.0))
                Text(move || format!("Left-edge swipe: {}", edge.get().status()), test_id: "lab-edge-status", style: move || readout_style().flex_grow(1.0))
            }
            Text(move || format!("Gesture log · {} events", log.with(|l| l.total)), test_id: "lab-log-title", style: caption_style)
            Node(test_id: "lab-log", style: TypedStyle::col().width_pct(100.0).min_height_px(204.0).gap(3.0)) {
                {rows}
                Text(
                    "Use any panel: its recognizers' transitions appear here.",
                    style: move || {
                        let empty = log.with(|l| l.entries.is_empty());
                        caption_style().display(if empty { Display::Flex } else { Display::None })
                    },
                )
            }
        }
    });
    panel(
        "panel-lab",
        "Manual and custom recognizers",
        "Gesture::manual() activated by the app, TwoFingerTapRecognizer, and EdgeSwipeRecognizer on the strip along the left edge. The log lists the last 8 transitions of every gesture in the showcase.",
        body,
    )
}
