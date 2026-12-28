//! Familiar video-player overlay chrome: centered HUD pills and RTL-aware interactive scrubber
//! with zero-alloc `Node::width` fast-lane fills, pointer-ID tracking, and live `KeyedRemount`
//! storyboard preview.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify, InteractionEvent, ValidatedEvent};
use nativeview_media_fit::{Framing, ImageFit};
use nativeview_reactive::{CopyProp, LocalSignal, Memo};
use nativeview_store::Length;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaLive, AriaRole, AriaTriState, Interaction, PointerCaptureMode, PointerEvents, Position,
};
use nativeview_view::{table_effect, view, AriaProps, KeyedRemount, Modifier, Node, Show};

use crate::controls::{
    format_media_time, format_rate_label, SkipDirection, VideoCommandSink, VideoControlsController,
    VideoKey, VideoKeyInput, VideoKeyOutcome,
};

use super::transport::build_transport_row;
use super::VideoPlayerViewProps;

pub(super) const INK_LIGHT: ColorRgba = ColorRgba::rgb(248, 250, 252);
pub(super) const INK_MUTED: ColorRgba = ColorRgba::rgb(226, 232, 240);
const PILL_BG: ColorRgba = ColorRgba::rgba(15, 23, 42, 215);

/// Shared active pointer-ID ownership across scrubber and volume slider so Escape, media swaps,
/// native-controls switches, and disposal tear down all custom pointer state atomically.
#[derive(Clone)]
pub(super) struct OverlayPointers {
    pub(super) scrubber_ptr: Rc<Cell<Option<u32>>>,
    pub(super) volume_ptr: Rc<Cell<Option<u32>>>,
}

impl OverlayPointers {
    pub(super) fn new() -> Self {
        Self {
            scrubber_ptr: Rc::new(Cell::new(None)),
            volume_ptr: Rc::new(Cell::new(None)),
        }
    }

    #[inline]
    pub(super) fn clear_active(&self) {
        self.scrubber_ptr.set(None);
        self.volume_ptr.set(None);
    }
}

/// Tracks which interactive descendant currently holds keyboard focus so root shortcuts never
/// steal button activation (`Space`) or focused slider arrow keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum FocusedControl {
    #[default]
    None,
    Button,
    Scrubber,
    VolumeSlider,
}

#[inline]
pub(super) fn tri_state(on: bool) -> AriaTriState {
    if on { AriaTriState::True } else { AriaTriState::False }
}

/// Shared keyboard eligibility guard across toggle buttons, sliders, and root shortcuts:
/// rejects IME composition, editable text inputs, OS modifier chords, and (for non-continuous
/// shortcuts) auto-repeat.
#[inline]
pub(super) fn is_key_eligible(ev: &ValidatedEvent<'_>, allow_repeat: bool) -> bool {
    !ev.is_composing()
        && !ev.in_text_input()
        && !ev.ctrl()
        && !ev.alt()
        && !ev.meta()
        && (allow_repeat || !ev.repeat())
}

#[inline]
fn hud_row_style(top: Dimension) -> TypedStyle {
    TypedStyle::row()
        .position(Position::Absolute)
        .inset_top(top)
        .inset_left_px(0.0)
        .inset_right_px(0.0)
        .justify(FlexJustify::Center)
        .pointer_events_none()
}

#[inline]
fn hud_pill_style(show: bool) -> TypedStyle {
    TypedStyle::row()
        .padding_xy(12.0, 6.0)
        .radius(999.0)
        .bg(PILL_BG)
        .opacity(if show { 1.0 } else { 0.0 })
        .pointer_events_none()
}

/// Static base style for a horizontal slider track fill (position/color/radius stay static so
/// steady-state percentage updates run strictly on the allocation-free `Node::width` fast lane).
#[inline]
pub(super) fn track_fill_base_style(bg: ColorRgba, rtl: bool) -> TypedStyle {
    let base = TypedStyle::new()
        .position(Position::Absolute)
        .inset_top_px(0.0)
        .height_pct(100.0)
        .radius(999.0)
        .bg(bg)
        .pointer_events_none();
    if rtl { base.inset_right_px(0.0) } else { base.inset_left_px(0.0) }
}

pub(super) fn focusable_mod(
    enabled_fn: impl Fn() -> bool + 'static,
    capture_on_down: bool,
) -> impl Modifier + 'static {
    table_effect(enabled_fn, move |tx, node, &enabled: &bool| {
        let mut ed = tx
            .edit::<Interaction>(node)
            .disabled(!enabled)
            .focusable(enabled)
            .tab_index(Some(if enabled { 0 } else { -1 }));
        if capture_on_down {
            ed = ed.capture_mode(if enabled {
                PointerCaptureMode::OnPrimaryDown
            } else {
                PointerCaptureMode::None
            });
        }
        let _ = ed;
    })
}

pub(super) fn bind_control_focus(
    node: Node,
    kind: FocusedControl,
    controller: LocalSignal<VideoControlsController>,
    focus_target: LocalSignal<FocusedControl>,
) -> Node {
    node.on_focus(move |cx| {
        focus_target.set(kind);
        let now_ms = cx.event().timestamp().0 / 1000;
        controller.with_mut(|c| c.set_controls_focused(true, now_ms));
    })
    .on_blur(move |cx| {
        if focus_target.get() == kind {
            focus_target.set(FocusedControl::None);
        }
        let now_ms = cx.event().timestamp().0 / 1000;
        controller.with_mut(|c| c.set_controls_focused(false, now_ms));
    })
}

pub(super) fn bind_button_keys(node: Node, on_activate: impl Fn(u64) + 'static) -> Node {
    node.on_key(InteractionEvent::KeyDown, move |cx| {
        let (eligible, matches_key, now_ms) = {
            let ev = cx.event();
            (
                is_key_eligible(ev, false),
                matches!(ev.key(), " " | "Spacebar" | "Enter"),
                ev.timestamp().0 / 1000,
            )
        };
        if eligible && matches_key {
            cx.prevent_default();
            cx.stop_propagation();
            on_activate(now_ms);
        }
    })
}

pub(super) fn build_overlay(
    props: CopyProp<VideoPlayerViewProps>,
    controller: LocalSignal<VideoControlsController>,
    focus_target: LocalSignal<FocusedControl>,
    pip_reconciled: Memo<bool>,
    pointers: OverlayPointers,
    dispatch: Arc<dyn Fn(&VideoCommandSink) + 'static>,
    time_secs: Memo<(u64, u64)>,
) -> Node {
    let controls_vis = Memo::new(move || controller.with(|c| c.state().controls_visible));
    let hold_speed = Memo::new(move || controller.with(|c| c.state().hold_speed_active));
    let rate_x100 = Memo::new(move || {
        controller.with(|c| (c.state().playback.playback_rate * 100.0).round() as u32)
    });
    let skip_fb = Memo::new(move || controller.with(|c| c.state().skip_feedback));
    let spinner_vis = Memo::new(move || {
        controller.with(|c| c.state().spinner_visible && c.state().skip_feedback.is_none())
    });
    let announcement_sig = Memo::new(move || {
        controller.with(|c| {
            let a = c.state().announcement.as_bytes();
            (a.len(), nativeview_abi::xxh64(a, a.len() as u64))
        })
    });
    let announcement = Memo::new(move || {
        let _ = announcement_sig.get();
        controller.with_untracked(|c| c.state().announcement.clone())
    });

    let live_region = Node::new()
        .test_id("nv-video-live-region")
        .aria(AriaProps::new().role(AriaRole::Status).live(AriaLive::Polite))
        .style(TypedStyle::new().opacity(0.0).pointer_events_none())
        .child(view! { Text(move || announcement.get()) });

    let speed_badge = Node::new()
        .style(hud_row_style(Dimension::Points(12.0)))
        .child(
            Node::new()
                .test_id("nv-video-speed-badge")
                .aria(AriaProps::new().hidden(move || !hold_speed.get()))
                .style(move || hud_pill_style(hold_speed.get()))
                .child(view! {
                    Text(
                        move || format!("{} Speed", format_rate_label(rate_x100.get() as f32 / 100.0)),
                        style: TypedStyle::new().font_size(12.0).color(INK_LIGHT),
                    )
                }),
        );

    let spinner = Node::new()
        .style(hud_row_style(Dimension::Percent(40.0)))
        .child(
            Node::new()
                .test_id("nv-video-spinner")
                .aria(AriaProps::new().role(AriaRole::Status).hidden(move || !spinner_vis.get()))
                .style(move || hud_pill_style(spinner_vis.get()))
                .child(view! { Text("Buffering…", style: TypedStyle::new().font_size(12.0).color(INK_LIGHT)) }),
        );

    let skip_hud = Node::new()
        .style(hud_row_style(Dimension::Percent(52.0)))
        .child(
            Node::new()
                .test_id("nv-video-skip-hud")
                .aria(AriaProps::new().hidden(move || skip_fb.get().is_none()))
                .style(move || hud_pill_style(skip_fb.get().is_some()))
                .child(view! {
                    Text(
                        move || match skip_fb.get() {
                            Some(fb) => {
                                let secs = fb.total_delta_ms.0 / 1000;
                                match fb.direction {
                                    SkipDirection::Back => format!("−{secs}s"),
                                    SkipDirection::Forward => format!("+{secs}s"),
                                }
                            }
                            None => String::new(),
                        },
                        style: TypedStyle::new().font_size(13.0).color(INK_LIGHT),
                    )
                }),
        );

    let scrubber = build_scrubber(
        props,
        controller,
        focus_target,
        controls_vis,
        pointers.clone(),
        Arc::clone(&dispatch),
        time_secs,
    );
    let transport = build_transport_row(
        controller,
        focus_target,
        controls_vis,
        pip_reconciled,
        rate_x100,
        pointers.clone(),
        dispatch,
        time_secs,
    );

    let controls_bar = Node::new()
        .test_id("nv-video-controls-bar")
        .aria(AriaProps::new().hidden(move || !controls_vis.get()))
        .with(table_effect(
            move || controls_vis.get(),
            move |tx, node, &vis: &bool| { tx.edit::<Interaction>(node).disabled(!vis); },
        ))
        .on_pointer(InteractionEvent::PointerEnter, move |cx| {
            let now_ms = cx.event().timestamp().0 / 1000;
            controller.with_mut(|c| c.pointer_move(now_ms, true));
        })
        .on_pointer(InteractionEvent::PointerLeave, move |cx| {
            let now_ms = cx.event().timestamp().0 / 1000;
            controller.with_mut(|c| c.pointer_leave(now_ms));
        })
        .style(move || {
            let vis = controls_vis.get();
            TypedStyle::col()
                .position(Position::Absolute)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .padding_xy(12.0, 8.0)
                .gap(4.0)
                .bg(ColorRgba::rgba(10, 14, 22, 204))
                .opacity(if vis { 1.0 } else { 0.0 })
                .pointer_events(if vis { PointerEvents::Auto } else { PointerEvents::None })
        })
        .child(scrubber)
        .child(transport);

    Node::new()
        .test_id("nv-video-overlay-layer")
        .style(
            TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .pointer_events_none(),
        )
        .child(live_region)
        .child(speed_badge)
        .child(spinner)
        .child(skip_hud)
        .child(controls_bar)
}

fn build_scrubber(
    props: CopyProp<VideoPlayerViewProps>,
    controller: LocalSignal<VideoControlsController>,
    focus_target: LocalSignal<FocusedControl>,
    controls_vis: Memo<bool>,
    pointers: OverlayPointers,
    dispatch: Arc<dyn Fn(&VideoCommandSink) + 'static>,
    time_secs: Memo<(u64, u64)>,
) -> Node {
    let rtl_memo = Memo::new(move || controller.with(|c| c.config().rtl));
    let scrub_visible = Memo::new(move || controller.with(|c| c.state().scrub.dragging || c.state().scrub.hovering));
    let preview_frame_sig = Memo::new(move || {
        controller.with(|c| {
            c.state().scrub.frame.as_ref().map(|f| {
                let b = f.uri.as_bytes();
                (b.len(), nativeview_abi::xxh64(b, b.len() as u64), f.view_box)
            })
        })
    });
    let preview_frame = Memo::new(move || {
        let _ = preview_frame_sig.get();
        controller.with_untracked(|c| c.state().scrub.frame.clone())
    });

    let preview_card = Show::new(
        move || scrub_visible.get(),
        move || {
            let frame_slot = KeyedRemount::new(
                move || preview_frame.get(),
                move |frame_opt| {
                    let renderer_opt = props.with(|p| p.render_preview_frame.clone());
                    if let (Some(frame), Some(render_fn)) = (frame_opt, renderer_opt) {
                        let framing = Framing::new(ImageFit::Cover).with_view_box(frame.view_box);
                        Node::new()
                            .test_id("nv-video-scrub-preview-frame")
                            .style(TypedStyle::new().width_px(120.0).height_px(68.0).radius(4.0))
                            .child(render_fn(frame, framing))
                    } else {
                        Node::new()
                    }
                },
            );
            Node::new()
                .test_id("nv-video-scrub-preview")
                .style(
                    TypedStyle::col()
                        .align(FlexAlign::Center)
                        .gap(4.0)
                        .padding_xy(8.0, 4.0)
                        .radius(6.0)
                        .bg(PILL_BG)
                        .pointer_events_none(),
                )
                .child(frame_slot)
                .child(view! {
                    Text(
                        move || format_media_time(controller.with(|c| c.state().scrub.preview_ms.0)),
                        style: TypedStyle::new().font_size(11.0).color(INK_LIGHT),
                    )
                })
        },
    );

    // Zero-alloc steady-state fills: direction updates only when `rtl_memo` flips; width runs on
    // the allocation-free `Node::width` fast lane (`Length::percent`).
    let buffered = Node::new()
        .test_id("nv-video-scrubber-buffered")
        .style(move || track_fill_base_style(ColorRgba::rgba(255, 255, 255, 110), rtl_memo.get()))
        .width(move || {
            let pct = controller.with(|c| {
                let p = c.state().playback;
                if p.duration_ms > 0 {
                    ((p.buffered_ms as f32 / p.duration_ms as f32) * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                }
            });
            Length::percent(pct)
        });

    let played = Node::new()
        .test_id("nv-video-scrubber-played")
        .style(move || track_fill_base_style(INK_LIGHT, rtl_memo.get()))
        .width(move || {
            let pct = controller.with(|c| {
                let st = c.state();
                if st.scrub.dragging {
                    (st.scrub.ratio * 100.0).clamp(0.0, 100.0)
                } else if st.playback.duration_ms > 0 {
                    ((st.playback.position_ms as f32 / st.playback.duration_ms as f32) * 100.0)
                        .clamp(0.0, 100.0)
                } else {
                    0.0
                }
            });
            Length::percent(pct)
        });

    let (d_down, d_up, d_key) = (Arc::clone(&dispatch), Arc::clone(&dispatch), dispatch);
    let (p_down, p_move, p_up, p_cancel, p_lost) = (
        pointers.clone(),
        pointers.clone(),
        pointers.clone(),
        pointers.clone(),
        pointers,
    );
    let bar = bind_control_focus(
        Node::new()
            .test_id("nv-video-scrubber")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Slider)
                    .label("Seek timeline")
                    .value_min(0.0f32)
                    .value_max(move || controller.with(|c| c.state().playback.duration_ms as f32))
                    .value_now(move || controller.with(|c| {
                        let st = c.state();
                        if st.scrub.dragging { st.scrub.preview_ms.0 as f32 } else { st.playback.position_ms as f32 }
                    }))
                    .value_text(move || {
                        let (cur_s, dur_s) = time_secs.get();
                        format!("{} of {}", format_media_time(cur_s * 1000), format_media_time(dur_s * 1000))
                    }),
            )
            .with(focusable_mod(move || controls_vis.get(), true))
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let (input_opt, now_ms) = {
                    let ev = cx.event();
                    let Some(key) = VideoKey::from_dom_key(ev.key()).filter(|k| k.is_scrub_key()) else {
                        return;
                    };
                    let allow_repeat = matches!(key, VideoKey::ArrowLeft | VideoKey::ArrowRight);
                    if !is_key_eligible(ev, allow_repeat) {
                        return;
                    }
                    (
                        Some(VideoKeyInput {
                            key,
                            shift: ev.shift(),
                            ctrl: false,
                            alt: false,
                            meta: false,
                            is_composing: false,
                            target_is_text_input: false,
                            repeat: ev.repeat(),
                        }),
                        ev.timestamp().0 / 1000,
                    )
                };
                let Some(input) = input_opt else { return };
                let mut cmds = VideoCommandSink::new();
                if controller.with_mut(|c| c.handle_key(input, now_ms, &mut cmds)) == VideoKeyOutcome::Handled {
                    cx.prevent_default();
                    cx.stop_propagation();
                    d_key(&cmds);
                }
            })
            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                let ev = cx.event();
                if !ev.is_primary() || ev.pointer_button() != 0 || p_down.scrubber_ptr.get().is_some() {
                    return;
                }
                p_down.scrubber_ptr.set(Some(ev.pointer_id()));
                let (now_ms, ratio) = (ev.timestamp().0 / 1000, ev.target_norm_x().unwrap_or(0.0));
                let prov = props.with(|p| p.preview_provider.clone());
                let mut cmds = VideoCommandSink::new();
                controller.with_mut(|c| c.begin_scrub(now_ms, ratio, prov.as_ref().map(|p| move |ms, dur| p(ms, dur)), &mut cmds));
                d_down(&cmds);
            })
            .on_pointer(InteractionEvent::PointerMove, move |cx| {
                let ev = cx.event();
                let (now_ms, ratio, pid) = (ev.timestamp().0 / 1000, ev.target_norm_x().unwrap_or(0.0), ev.pointer_id());
                let prov = props.with(|p| p.preview_provider.clone());
                if let Some(active) = p_move.scrubber_ptr.get() {
                    if active != pid { return; }
                    controller.with_mut(|c| c.update_scrub(now_ms, ratio, prov.as_ref().map(|p| move |ms, dur| p(ms, dur))));
                } else {
                    controller.with_mut(|c| c.hover_scrub(ratio, prov.as_ref().map(|p| move |ms, dur| p(ms, dur))));
                }
            })
            .on_pointer(InteractionEvent::PointerUp, move |cx| {
                let ev = cx.event();
                if p_up.scrubber_ptr.get() != Some(ev.pointer_id()) { return; }
                p_up.scrubber_ptr.set(None);
                let now_ms = ev.timestamp().0 / 1000;
                let mut cmds = VideoCommandSink::new();
                let committed = controller.with_mut(|c| c.commit_scrub_at(now_ms, ev.target_norm_x(), &mut cmds));
                if let Some(commit) = committed {
                    d_up(&cmds);
                    props.with(|p| {
                        if let Some(cb) = &p.on_scrub_commit {
                            cb(commit.position_ms.0, commit.release_velocity);
                        }
                    });
                }
            })
            .on_pointer(InteractionEvent::PointerCancel, move |cx| {
                if p_cancel.scrubber_ptr.get() == Some(cx.event().pointer_id()) {
                    p_cancel.scrubber_ptr.set(None);
                    let now_ms = cx.event().timestamp().0 / 1000;
                    controller.with_mut(|c| c.cancel_scrub(now_ms));
                }
            })
            .on_pointer(InteractionEvent::LostPointerCapture, move |cx| {
                if p_lost.scrubber_ptr.get() == Some(cx.event().pointer_id()) {
                    p_lost.scrubber_ptr.set(None);
                    let now_ms = cx.event().timestamp().0 / 1000;
                    controller.with_mut(|c| c.cancel_scrub(now_ms));
                }
            })
            .on_pointer(InteractionEvent::PointerLeave, move |cx| {
                let now_ms = cx.event().timestamp().0 / 1000;
                controller.with_mut(|c| c.leave_scrub(now_ms));
            })
            .style(TypedStyle::col().width_pct(100.0).height_px(28.0).justify(FlexJustify::Center))
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .position(Position::Relative)
                            .width_pct(100.0)
                            .height_px(6.0)
                            .radius(999.0)
                            .bg(ColorRgba::rgba(255, 255, 255, 64))
                            .pointer_events_none(),
                    )
                    .child(buffered)
                    .child(played),
            ),
        FocusedControl::Scrubber,
        controller,
        focus_target,
    );

    Node::new()
        .style(TypedStyle::col().width_pct(100.0).gap(4.0))
        .child(preview_card)
        .child(bar)
}
