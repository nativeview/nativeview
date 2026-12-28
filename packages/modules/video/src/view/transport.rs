//! Bottom transport row: Play/Pause, time display, Mute, pointer-ID-tracked accessible Volume
//! slider with zero-alloc `Node::width` fill & final-release sampling, capability-gated playback
//! speed selector, Captions, Picture-in-Picture, and Fullscreen.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_store::Length;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, Position};
use nativeview_view::{view, AriaProps, Node};

use crate::controls::{
    format_media_time, format_rate_label, VideoCommandSink, VideoControlsController, VideoKey,
};

use super::controls::{
    bind_button_keys, bind_control_focus, focusable_mod, is_key_eligible, track_fill_base_style,
    tri_state, FocusedControl, OverlayPointers, INK_LIGHT, INK_MUTED,
};

pub(super) fn build_transport_row(
    controller: LocalSignal<VideoControlsController>,
    focus_target: LocalSignal<FocusedControl>,
    controls_vis: Memo<bool>,
    pip_reconciled: Memo<bool>,
    rate_x100: Memo<u32>,
    pointers: OverlayPointers,
    dispatch: Arc<dyn Fn(&VideoCommandSink) + 'static>,
    time_secs: Memo<(u64, u64)>,
) -> Node {
    let vis = move || controls_vis.get();
    let supports_rate = Memo::new(move || controller.with(|c| c.state().capabilities.supports_rate_control));
    let supports_pip = Memo::new(move || {
        pip_reconciled.get() && controller.with(|c| c.state().capabilities.supports_pip)
    });

    let (d_play, d_play_k) = (Arc::clone(&dispatch), Arc::clone(&dispatch));
    let play_btn = bind_button_keys(
        bind_control_focus(
            Node::new()
                .test_id("nv-video-play-btn")
                .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                    controller.with(|c| if c.state().playback.state == crate::VideoPlaybackState::Playing { "Pause" } else { "Play" })
                }))
                .with(focusable_mod(vis, false))
                .on_press(move |cx| {
                    let mut cmds = VideoCommandSink::new();
                    controller.with_mut(|c| c.toggle_play_pause(cx.event().timestamp().0 / 1000, &mut cmds));
                    d_play(&cmds);
                })
                .style(TypedStyle::new().padding_xy(8.0, 4.0).radius(6.0))
                .child(view! {
                    Text(
                        move || controller.with(|c| if c.state().playback.state == crate::VideoPlaybackState::Playing { "Pause" } else { "Play" }),
                        style: TypedStyle::new().font_size(13.0).color(INK_LIGHT),
                    )
                }),
            FocusedControl::Button,
            controller,
            focus_target,
        ),
        move |now_ms| {
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| c.toggle_play_pause(now_ms, &mut cmds));
            d_play_k(&cmds);
        },
    );

    let time_label = view! {
        Text(
            move || {
                let (cur_s, dur_s) = time_secs.get();
                format!("{} / {}", format_media_time(cur_s * 1000), format_media_time(dur_s * 1000))
            },
            test_id: "nv-video-time",
            style: TypedStyle::new().font_size(12.0).color(INK_MUTED),
        )
    };

    let (d_mute, d_mute_k) = (Arc::clone(&dispatch), Arc::clone(&dispatch));
    let mute_btn = bind_button_keys(
        bind_control_focus(
            Node::new()
                .test_id("nv-video-mute-btn")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(move || controller.with(|c| if c.state().playback.muted { "Unmute" } else { "Mute" }))
                        .pressed(move || tri_state(controller.with(|c| c.state().playback.muted))),
                )
                .with(focusable_mod(vis, false))
                .on_press(move |_| {
                    let mut cmds = VideoCommandSink::new();
                    controller.with_mut(|c| c.toggle_mute(&mut cmds));
                    d_mute(&cmds);
                })
                .style(TypedStyle::new().padding_xy(8.0, 4.0).radius(6.0))
                .child(view! {
                    Text(
                        move || controller.with(|c| if c.state().playback.muted { "Muted" } else { "Audio" }),
                        style: TypedStyle::new().font_size(12.0).color(INK_LIGHT),
                    )
                }),
            FocusedControl::Button,
            controller,
            focus_target,
        ),
        move |_| {
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| c.toggle_mute(&mut cmds));
            d_mute_k(&cmds);
        },
    );

    let (vp_down, vp_move, vp_up, vp_cancel, vp_lost) = (
        pointers.clone(),
        pointers.clone(),
        pointers.clone(),
        pointers.clone(),
        pointers,
    );
    let (d_vd, d_vm, d_vu, d_vk) = (
        Arc::clone(&dispatch),
        Arc::clone(&dispatch),
        Arc::clone(&dispatch),
        Arc::clone(&dispatch),
    );
    let vol_slider = bind_control_focus(
        Node::new()
            .test_id("nv-video-volume-slider")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Slider)
                    .label("Volume")
                    .value_min(0.0f32)
                    .value_max(100.0f32)
                    .value_now(move || controller.with(|c| {
                        let p = c.state().playback;
                        if p.muted { 0.0 } else { (p.volume * 100.0).round() }
                    })),
            )
            .with(focusable_mod(vis, true))
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let key_opt = {
                    let ev = cx.event();
                    let key = VideoKey::from_dom_key(ev.key());
                    let allow_repeat = key.is_some_and(VideoKey::allows_repeat);
                    if is_key_eligible(ev, allow_repeat) { key } else { None }
                };
                let mut cmds = VideoCommandSink::new();
                let handled = match key_opt {
                    Some(VideoKey::ArrowLeft | VideoKey::ArrowDown) => {
                        controller.with_mut(|c| {
                            let step = c.config().volume_step.abs();
                            let v = c.state().playback.volume;
                            c.set_volume(v - step, &mut cmds);
                        });
                        true
                    }
                    Some(VideoKey::ArrowRight | VideoKey::ArrowUp) => {
                        controller.with_mut(|c| {
                            let step = c.config().volume_step.abs();
                            let v = c.state().playback.volume;
                            c.set_volume(v + step, &mut cmds);
                        });
                        true
                    }
                    Some(VideoKey::Home) => {
                        controller.with_mut(|c| c.set_volume(0.0, &mut cmds));
                        true
                    }
                    Some(VideoKey::End) => {
                        controller.with_mut(|c| c.set_volume(1.0, &mut cmds));
                        true
                    }
                    _ => false,
                };
                if handled {
                    cx.prevent_default();
                    cx.stop_propagation();
                    d_vk(&cmds);
                }
            })
            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                let ev = cx.event();
                if !ev.is_primary() || ev.pointer_button() != 0 || vp_down.volume_ptr.get().is_some() {
                    return;
                }
                vp_down.volume_ptr.set(Some(ev.pointer_id()));
                let mut cmds = VideoCommandSink::new();
                controller.with_mut(|c| c.set_volume(ev.target_norm_x().unwrap_or(1.0), &mut cmds));
                d_vd(&cmds);
            })
            .on_pointer(InteractionEvent::PointerMove, move |cx| {
                let ev = cx.event();
                if vp_move.volume_ptr.get() != Some(ev.pointer_id()) { return; }
                let mut cmds = VideoCommandSink::new();
                controller.with_mut(|c| c.set_volume(ev.target_norm_x().unwrap_or(1.0), &mut cmds));
                d_vm(&cmds);
            })
            .on_pointer(InteractionEvent::PointerUp, move |cx| {
                let ev = cx.event();
                if vp_up.volume_ptr.get() != Some(ev.pointer_id()) { return; }
                if let Some(final_x) = ev.target_norm_x() {
                    let mut cmds = VideoCommandSink::new();
                    controller.with_mut(|c| c.set_volume(final_x, &mut cmds));
                    d_vu(&cmds);
                }
                vp_up.volume_ptr.set(None);
            })
            .on_pointer(InteractionEvent::PointerCancel, move |cx| {
                if vp_cancel.volume_ptr.get() == Some(cx.event().pointer_id()) {
                    vp_cancel.volume_ptr.set(None);
                }
            })
            .on_pointer(InteractionEvent::LostPointerCapture, move |cx| {
                if vp_lost.volume_ptr.get() == Some(cx.event().pointer_id()) {
                    vp_lost.volume_ptr.set(None);
                }
            })
            .style(TypedStyle::col().width_px(56.0).height_px(28.0).justify(FlexJustify::Center))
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
                    .child(
                        Node::new()
                            .style(track_fill_base_style(INK_LIGHT, false))
                            .width(move || {
                                let pct = controller.with(|c| {
                                    let p = c.state().playback;
                                    if p.muted { 0.0 } else { (p.volume * 100.0).clamp(0.0, 100.0) }
                                });
                                Length::percent(pct)
                            }),
                    ),
            ),
        FocusedControl::VolumeSlider,
        controller,
        focus_target,
    );

    let (d_rate, d_rate_k) = (Arc::clone(&dispatch), Arc::clone(&dispatch));
    let rate_btn = bind_button_keys(
        bind_control_focus(
            Node::new()
                .test_id("nv-video-rate-btn")
                .aria(AriaProps::new().role(AriaRole::Button).label("Change playback speed"))
                .with(focusable_mod(move || controls_vis.get() && supports_rate.get(), false))
                .on_press(move |_| {
                    let mut cmds = VideoCommandSink::new();
                    controller.with_mut(|c| { let _ = c.cycle_playback_rate(&mut cmds); });
                    d_rate(&cmds);
                })
                .style(move || {
                    let ok = supports_rate.get();
                    TypedStyle::new().padding_xy(6.0, 4.0).radius(6.0).opacity(if ok { 1.0 } else { 0.4 })
                })
                .child(view! {
                    Text(
                        move || format_rate_label(rate_x100.get() as f32 / 100.0),
                        style: TypedStyle::new().font_size(12.0).color(INK_LIGHT),
                    )
                }),
            FocusedControl::Button,
            controller,
            focus_target,
        ),
        move |_| {
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| { let _ = c.cycle_playback_rate(&mut cmds); });
            d_rate_k(&cmds);
        },
    );

    let (d_cc, d_cc_k) = (Arc::clone(&dispatch), Arc::clone(&dispatch));
    let cc_btn = bind_button_keys(
        bind_control_focus(
            Node::new()
                .test_id("nv-video-captions-btn")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(move || if controller.with(|c| c.state().captions_enabled) { "Disable captions" } else { "Enable captions" })
                        .pressed(move || tri_state(controller.with(|c| c.state().captions_enabled))),
                )
                .with(focusable_mod(vis, false))
                .on_press(move |_| {
                    let mut cmds = VideoCommandSink::new();
                    controller.with_mut(|c| c.toggle_captions(&mut cmds));
                    d_cc(&cmds);
                })
                .style(TypedStyle::new().padding_xy(6.0, 4.0).radius(6.0))
                .child(view! { Text("CC", style: TypedStyle::new().font_size(12.0).color(INK_LIGHT)) }),
            FocusedControl::Button,
            controller,
            focus_target,
        ),
        move |_| {
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| c.toggle_captions(&mut cmds));
            d_cc_k(&cmds);
        },
    );

    let (d_pip, d_pip_k) = (Arc::clone(&dispatch), Arc::clone(&dispatch));
    let pip_btn = bind_button_keys(
        bind_control_focus(
            Node::new()
                .test_id("nv-video-pip-btn")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(move || if controller.with(|c| c.state().pip_active) { "Exit Picture-in-Picture" } else { "Enter Picture-in-Picture" })
                        .pressed(move || tri_state(controller.with(|c| c.state().pip_active))),
                )
                .with(focusable_mod(move || controls_vis.get() && supports_pip.get(), false))
                .on_press(move |_| {
                    if !supports_pip.get() { return; }
                    let mut cmds = VideoCommandSink::new();
                    controller.with_mut(|c| { let _ = c.toggle_pip(&mut cmds); });
                    d_pip(&cmds);
                })
                .style(move || {
                    let ok = supports_pip.get();
                    TypedStyle::new().padding_xy(6.0, 4.0).radius(6.0).opacity(if ok { 1.0 } else { 0.4 })
                })
                .child(view! {
                    Text(
                        move || controller.with(|c| if c.state().pip_active { "Exit PiP" } else { "PiP" }),
                        style: TypedStyle::new().font_size(12.0).color(INK_LIGHT),
                    )
                }),
            FocusedControl::Button,
            controller,
            focus_target,
        ),
        move |_| {
            if !supports_pip.get() { return; }
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| { let _ = c.toggle_pip(&mut cmds); });
            d_pip_k(&cmds);
        },
    );

    let (d_fs, d_fs_k) = (Arc::clone(&dispatch), dispatch);
    let fs_btn = bind_button_keys(
        bind_control_focus(
            Node::new()
                .test_id("nv-video-fullscreen-btn")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(move || if controller.with(|c| c.state().fullscreen_active) { "Exit fullscreen" } else { "Enter fullscreen" })
                        .pressed(move || tri_state(controller.with(|c| c.state().fullscreen_active))),
                )
                .with(focusable_mod(vis, false))
                .on_press(move |_| {
                    let mut cmds = VideoCommandSink::new();
                    controller.with_mut(|c| c.toggle_fullscreen(&mut cmds));
                    d_fs(&cmds);
                })
                .style(TypedStyle::new().padding_xy(6.0, 4.0).radius(6.0))
                .child(view! {
                    Text(
                        move || if controller.with(|c| c.state().fullscreen_active) { "Exit FS" } else { "FS" },
                        style: TypedStyle::new().font_size(12.0).color(INK_LIGHT),
                    )
                }),
            FocusedControl::Button,
            controller,
            focus_target,
        ),
        move |_| {
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| c.toggle_fullscreen(&mut cmds));
            d_fs_k(&cmds);
        },
    );

    Node::new()
        .style(
            TypedStyle::row()
                .width_pct(100.0)
                .flex_wrap(FlexWrap::Wrap)
                .gap(8.0)
                .align(FlexAlign::Center)
                .justify(FlexJustify::SpaceBetween),
        )
        .child(
            Node::new()
                .style(TypedStyle::row().align(FlexAlign::Center).gap(6.0))
                .child(play_btn)
                .child(time_label),
        )
        .child(
            Node::new()
                .style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).align(FlexAlign::Center).gap(6.0))
                .child(mute_btn)
                .child(vol_slider)
                .child(rate_btn)
                .child(cc_btn)
                .child(pip_btn)
                .child(fs_btn),
        )
}
