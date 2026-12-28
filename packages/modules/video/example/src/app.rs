//! Interactive `view!` UI for the standalone `nativeview-video` showcase.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{use_direct_event, use_direct_host};
use nativeview_reactive::{create_effect, untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, Skin, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_video::{
    VideoEvent, VideoPlayer, EVENT_ENDED, EVENT_ERROR, EVENT_PIP_CHANGED, EVENT_PROGRESS,
    EVENT_READY, EVENT_STATE_CHANGED, NV_MOD_VIDEO_SERVICE_ID,
};
use nativeview_view::{component, table_effect, view, AnyView, View};

use crate::actions::{
    apply_selected_source, close_video_session, create_video_session, query_video_capabilities,
    refresh_video_snapshot, video_pause, video_play, video_seek_demo, video_set_rate,
    video_set_volume, video_toggle_looping, video_toggle_muted,
};
use crate::state::{
    format_video_capabilities, format_video_snapshot, video_uri_policy_label, VideoShowcaseState,
    VIDEO_FIT_OPTIONS, VIDEO_SOURCE_PRESETS,
};

fn apply_video_push_event(
    event_id: u32,
    payload: &[u8],
    state: LocalSignal<VideoShowcaseState>,
) {
    match VideoEvent::read_direct(event_id, payload) {
        Some(VideoEvent::Ready {
            session_id,
            duration_ms,
            width,
            height,
        }) => state.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event = format!("ready(s={session_id}, {width}x{height}, {duration_ms}ms)");
        }),
        Some(VideoEvent::StateChanged {
            session_id,
            state: pb_state,
        }) => state.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event = format!("state(s={session_id}, {pb_state:?})");
        }),
        Some(VideoEvent::Progress {
            session_id,
            position_ms,
            duration_ms,
            buffered_ms,
        }) => state.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event =
                format!("progress(s={session_id}, pos={position_ms}/{duration_ms}, buf={buffered_ms})");
        }),
        Some(VideoEvent::Ended { session_id }) => state.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event = format!("ended(s={session_id})");
        }),
        Some(VideoEvent::Error {
            session_id,
            code,
            message,
        }) => state.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event = format!("error(s={session_id}, code={code}, {message})");
        }),
        Some(VideoEvent::PipChanged {
            session_id,
            active,
            rejected,
            request_gen,
        }) => state.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event = format!(
                "pip(s={session_id}, active={active}, rejected={rejected}, gen={request_gen})"
            );
        }),
        None => state.with_mut(|st| {
            st.last_op = "Push Event Error".to_owned();
            st.last_error = Some(format!("Malformed video push event (id={event_id})"));
        }),
    }
}

/// Root interactive `view!` component exercising `DirectVideoClient` (`0x001C`) and live
/// `nv.video_player` (`VideoPlayer`) presentation table mutations across Skia desktop and Web.
#[component]
pub fn VideoShowcaseApp() -> impl View {
    let host = use_direct_host();
    let state = LocalSignal::new(VideoShowcaseState::default());

    let host_boot = host.clone();
    create_effect(move || {
        let _rev = host_boot.binding_revision();
        untrack(|| {
            if host_boot.peek_env().is_some() {
                state.with_mut(|st| st.reset_video_host_state(false));
                query_video_capabilities(&host_boot, state, "Host Bound");
            } else {
                state.with_mut(|st| st.reset_video_host_state(true));
            }
        });
    });

    for event_id in [
        EVENT_READY,
        EVENT_STATE_CHANGED,
        EVENT_PROGRESS,
        EVENT_ENDED,
        EVENT_ERROR,
        EVENT_PIP_CHANGED,
    ] {
        use_direct_event(NV_MOD_VIDEO_SERVICE_ID, event_id, move |payload| {
            apply_video_push_event(event_id, payload, state);
        });
    }

    let video_modifier = table_effect(
        move || {
            state.with(|st| (st.session_id, st.fit, st.controls, st.selected_preset))
        },
        move |tx, node, &(sid, fit, controls, preset_idx)| {
            tx.edit::<VideoPlayer>(node)
                .session_id(nativeview_video::VideoSessionId(sid))
                .fit(fit)
                .controls(controls)
                .initial_src(VIDEO_SOURCE_PRESETS[preset_idx].uri);
        },
    );

    let source_buttons: Vec<AnyView> = VIDEO_SOURCE_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if state.with(|st| st.selected_preset) == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| {
                        state.with_mut(|st| {
                            st.selected_preset = idx;
                            st.last_op = format!("Selected {}", preset.label);
                            st.last_error = None;
                        });
                    },
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let fit_buttons: Vec<AnyView> = VIDEO_FIT_OPTIONS
        .iter()
        .copied()
        .map(|opt| {
            AnyView::new(view! {
                Button(
                    test_id: opt.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if state.with(|st| st.fit) == opt.mode {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| {
                        state.with_mut(|st| {
                            st.fit = opt.mode;
                            st.last_op = format!("Fit: {}", opt.mode.as_str());
                            st.last_error = None;
                        });
                    },
                ) {
                    Text(opt.label)
                }
            })
        })
        .collect();

    let host_caps = host.clone();
    let host_create = host.clone();
    let host_src = host.clone();
    let host_play = host.clone();
    let host_pause = host.clone();
    let host_seek = host.clone();
    let host_vol = host.clone();
    let host_mute = host.clone();
    let host_loop = host.clone();
    let host_rate_ok = host.clone();
    let host_rate_zero = host.clone();
    let host_rate_neg = host.clone();
    let host_refresh = host.clone();
    let host_close = host;

    let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "video-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(760.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(t.surface.base)
                        .radius(14.0)
                        .border(1.0, t.border.default)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Video Showcase",
                        test_id: "video-title",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(18.0).color(t.text.primary)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-session",
                            variant: move || {
                                if state.with(|st| st.session_id) != 0 {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || {
                                let sid = state.with(|st| st.session_id);
                                if sid == 0 {
                                    "Session: none".to_owned()
                                } else {
                                    format!("Session: #{sid}")
                                }
                            },
                        )
                        Badge(
                            test_id: "badge-uri-policy",
                            variant: move || {
                                let uri = VIDEO_SOURCE_PRESETS[state.with(|st| st.selected_preset)].uri;
                                if video_uri_policy_label(uri) == "Allowed Media URI" {
                                    BadgeVariant::Accent
                                } else {
                                    BadgeVariant::Danger
                                }
                            },
                            label: move || {
                                let uri = VIDEO_SOURCE_PRESETS[state.with(|st| st.selected_preset)].uri;
                                video_uri_policy_label(uri).to_owned()
                            },
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: move || {
                                if state.with(|st| st.last_error.is_some()) {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || state.with(|st| st.last_op.clone()),
                        )
                    }
                }

                Text(
                    "Direct-FFI VideoSpec (0x001C): session lifecycle, media URI policy, playback controls, rate validation, 48-byte POD snapshots, and live nv.video_player table.",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::new().font_size(12.0).color(t.text.secondary)
                    },
                )

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                            .bg(t.surface.raised)
                    },
                ) {
                    Text(
                        "1. Media Source URI & Presentation Fit (nv.video_player)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Node(style: TypedStyle::row().width_pct(100.0).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        {source_buttons}
                    }
                    Node(style: TypedStyle::row().width_pct(100.0).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        {fit_buttons}
                        Button(
                            test_id: "btn-toggle-controls",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                state.with_mut(|st| {
                                    st.controls = !st.controls;
                                    st.last_op = "Toggled Controls".to_owned();
                                    st.last_error = None;
                                });
                            },
                        ) {
                            Text(move || {
                                let c = state.with(|st| st.controls);
                                format!("Controls: {}", if c { "ON" } else { "OFF" })
                            })
                        }
                    }
                    Text(
                        move || VIDEO_SOURCE_PRESETS[state.with(|st| st.selected_preset)].uri.to_owned(),
                        test_id: "video-selected-uri",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.primary)
                        },
                    )
                }

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                            .bg(t.surface.raised)
                    },
                ) {
                    Text(
                        "2. Direct-FFI Playback & Validation Controls",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Node(style: TypedStyle::row().width_pct(100.0).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        Button(
                            test_id: "btn-capabilities",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| query_video_capabilities(&host_caps, state, "Capabilities"),
                        ) {
                            Text("Capabilities")
                        }
                        Button(
                            test_id: "btn-create-session",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| create_video_session(&host_create, state),
                        ) {
                            Text("Create Session")
                        }
                        Button(
                            test_id: "btn-set-source",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| apply_selected_source(&host_src, state),
                        ) {
                            Text("Set Source")
                        }
                        Button(
                            test_id: "btn-play",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| video_play(&host_play, state),
                        ) {
                            Text("Play")
                        }
                        Button(
                            test_id: "btn-pause",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| video_pause(&host_pause, state),
                        ) {
                            Text("Pause")
                        }
                        Button(
                            test_id: "btn-seek-15s",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| video_seek_demo(&host_seek, state),
                        ) {
                            Text("Seek 15s")
                        }
                        Button(
                            test_id: "btn-volume-half",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| video_set_volume(&host_vol, state, 0.5),
                        ) {
                            Text("Vol 50%")
                        }
                        Button(
                            test_id: "btn-toggle-muted",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| video_toggle_muted(&host_mute, state),
                        ) {
                            Text("Toggle Mute")
                        }
                        Button(
                            test_id: "btn-toggle-looping",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| video_toggle_looping(&host_loop, state),
                        ) {
                            Text("Toggle Loop")
                        }
                        Button(
                            test_id: "btn-rate-150",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| video_set_rate(&host_rate_ok, state, 1.5, "Rate 1.5x"),
                        ) {
                            Text("Rate 1.5x")
                        }
                        Button(
                            test_id: "btn-rate-zero",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| video_set_rate(&host_rate_zero, state, 0.0, "Rate 0.0"),
                        ) {
                            Text("Rate 0.0 (Invalid)")
                        }
                        Button(
                            test_id: "btn-rate-neg",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| video_set_rate(&host_rate_neg, state, -1.0, "Rate -1.0"),
                        ) {
                            Text("Rate -1.0 (Invalid)")
                        }
                        Button(
                            test_id: "btn-refresh-state",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| refresh_video_snapshot(&host_refresh, state),
                        ) {
                            Text("Refresh State")
                        }
                        Button(
                            test_id: "btn-close-session",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Destructive,
                            on_press: move |()| close_video_session(&host_close, state),
                        ) {
                            Text("Close Session")
                        }
                    }
                }

                Node(
                    test_id: "video-player-surface",
                    with: video_modifier,
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .height_px(140.0)
                            .radius(10.0)
                            .border(1.0, t.border.focus)
                            .bg(t.surface.sunken)
                    },
                )

                Node(
                    test_id: "video-inspector-card",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                            .bg(t.surface.sunken)
                    },
                ) {
                    Text(
                        move || format_video_capabilities(state.with(|st| st.capabilities)),
                        test_id: "video-capabilities-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || format_video_snapshot(state.with(|st| st.snapshot)),
                        test_id: "video-snapshot-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || {
                            state.with(|st| {
                                format!(
                                    "Table: sid={} | fit={} | controls={} | activeSrc={}",
                                    st.session_id,
                                    st.fit.as_str(),
                                    st.controls,
                                    if st.active_source.is_empty() {
                                        "(none)"
                                    } else {
                                        st.active_source.as_str()
                                    }
                                )
                            })
                        },
                        test_id: "video-table-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || {
                            state.with(|st| {
                                format!(
                                    "Push Events: {} | Last Event: {}",
                                    st.event_count, st.last_event
                                )
                            })
                        },
                        test_id: "video-events-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || {
                            state.with(|st| match st.last_error.as_deref() {
                                Some(err) => format!("Error: {err}"),
                                None => "Error: none".to_owned(),
                            })
                        },
                        test_id: "video-error-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(11.0).color(t.status.danger.text)
                        },
                    )
                }
            }
        }
    }
}
