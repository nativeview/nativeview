//! Interactive `view!` UI for the standalone `nativeview-webview` showcase.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{use_direct_event, use_direct_host};
use nativeview_reactive::{create_effect, untrack, SharedSignal, SharedSignalHandle};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Skin,
    TenantBrand, ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, table_effect, view, AnyView, View};
use nativeview_webview::{
    WebView, WebViewDirectEvent, EVENT_ERROR, EVENT_LOAD_END, EVENT_LOAD_START, EVENT_MESSAGE,
    NV_MOD_WEB_VIEW_SERVICE_ID,
};

use crate::actions::{
    close_webview_session, create_webview_session, load_demo_html, navigate_selected_url,
    query_webview_capabilities, refresh_webview_telemetry, send_webview_post_message,
    toggle_back_forward_policy, trigger_evaluate_script, webview_go_back, webview_go_forward,
};
use crate::state::{
    format_webview_capabilities, format_webview_nav_state, webview_policy_badge_label,
    WebViewShowcaseState, WEBVIEW_URL_PRESETS,
};

fn apply_webview_push_event(
    event_id: u32,
    payload: &[u8],
    snap: &SharedSignalHandle<WebViewShowcaseState>,
) {
    match WebViewDirectEvent::read_direct(event_id, payload) {
        Some(WebViewDirectEvent::LoadStart { session_id, url }) => snap.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event = format!("load_start(s={session_id}, {url})");
        }),
        Some(WebViewDirectEvent::LoadEnd {
            session_id,
            url,
            can_go_back,
            can_go_forward,
        }) => snap.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event = format!(
                "load_end(s={session_id}, {url}, back={can_go_back}, fwd={can_go_forward})"
            );
        }),
        Some(WebViewDirectEvent::Error {
            session_id,
            code,
            message,
        }) => snap.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event = format!("error(s={session_id}, code={code}, {message})");
        }),
        Some(WebViewDirectEvent::Message { session_id, body }) => snap.with_mut(|st| {
            st.event_count = st.event_count.saturating_add(1);
            st.last_event = format!("message(s={session_id}, {body})");
        }),
        None => snap.with_mut(|st| {
            st.last_op = "Push Event Error".to_owned();
            st.last_error = Some(format!("Malformed push event payload (id={event_id})"));
        }),
    }
}

/// Root interactive `view!` component exercising `DirectWebViewClient` (`0x001B`) and live
/// `nv.web_view` (`WebView`) presentation table mutations across Skia desktop and Web.
#[component]
pub fn WebViewShowcaseApp() -> impl View {
    let host = use_direct_host();
    let shared_state = SharedSignal::new(WebViewShowcaseState::default());
    let snap = shared_state.subscribe();

    let host_boot = host.clone();
    let snap_boot = snap.clone();
    create_effect(move || {
        let _rev = host_boot.binding_revision();
        untrack(|| {
            if host_boot.peek_env().is_some() {
                snap_boot.with_mut(|st| st.reset_webview_host_state(false));
                query_webview_capabilities(&host_boot, &snap_boot, "Host Bound");
            } else {
                snap_boot.with_mut(|st| st.reset_webview_host_state(true));
            }
        });
    });

    for event_id in [EVENT_LOAD_START, EVENT_LOAD_END, EVENT_ERROR, EVENT_MESSAGE] {
        let snap_ev = snap.clone();
        use_direct_event(NV_MOD_WEB_VIEW_SERVICE_ID, event_id, move |payload| {
            apply_webview_push_event(event_id, payload, &snap_ev);
        });
    }

    let snap_table = snap.clone();
    let webview_modifier = table_effect(
        move || snap_table.with(|st| (st.session_id, st.scrollable, st.selected_preset)),
        move |tx, node, &(sid, scrollable, preset_idx)| {
            tx.edit::<WebView>(node)
                .session_id(nativeview_webview::WebViewSessionId(sid))
                .scrollable(scrollable)
                .initial_url(WEBVIEW_URL_PRESETS[preset_idx].url);
        },
    );

    let preset_buttons: Vec<AnyView> = WEBVIEW_URL_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            let snap_var = snap.clone();
            let snap_set = snap.clone();
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if snap_var.with(|st| st.selected_preset) == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| {
                        snap_set.with_mut(|st| {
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

    let host_caps = host.clone();
    let snap_caps = snap.clone();
    let host_create = host.clone();
    let snap_create = snap.clone();
    let host_nav = host.clone();
    let snap_nav = snap.clone();
    let host_html = host.clone();
    let snap_html = snap.clone();
    let host_back = host.clone();
    let snap_back = snap.clone();
    let host_fwd = host.clone();
    let snap_fwd = snap.clone();
    let host_bf = host.clone();
    let snap_bf = snap.clone();
    let snap_bf_lbl = snap.clone();
    let host_refresh = host.clone();
    let snap_refresh = snap.clone();
    let host_post = host.clone();
    let snap_post = snap.clone();
    let host_eval = host.clone();
    let snap_eval = snap.clone();
    let shared_eval = shared_state.clone();
    let host_close = host;
    let snap_close = snap.clone();
    let snap_scroll_btn = snap.clone();
    let snap_scroll_lbl = snap.clone();

    let snap_sid_var = snap.clone();
    let snap_sid_lbl = snap.clone();
    let snap_pol_var = snap.clone();
    let snap_pol_lbl = snap.clone();
    let snap_op_var = snap.clone();
    let snap_op_lbl = snap.clone();
    let snap_url_sel = snap.clone();
    let snap_url_sum = snap.clone();
    let snap_caps_txt = snap.clone();
    let snap_nav_txt = snap.clone();
    let snap_cur_url = snap.clone();
    let snap_eval_txt = snap.clone();
    let snap_msg_txt = snap.clone();
    let snap_ev_txt = snap.clone();
    let snap_err_txt = snap.clone();

    let theme = ThemeConfig::new(Skin::Precision)
        .with_tenant(TenantBrand::DOCS)
        .resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "webview-showcase-root",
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
                        "NativeView WebView Showcase",
                        test_id: "webview-title",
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
                                if snap_sid_var.with(|st| st.session_id) != 0 {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || {
                                let sid = snap_sid_lbl.with(|st| st.session_id);
                                if sid == 0 {
                                    "Session: none".to_owned()
                                } else {
                                    format!("Session: #{sid}")
                                }
                            },
                        )
                        Badge(
                            test_id: "badge-url-policy",
                            variant: move || {
                                let url = WEBVIEW_URL_PRESETS[snap_pol_var.with(|st| st.selected_preset)].url;
                                if webview_policy_badge_label(url) == "Allowed URL" {
                                    BadgeVariant::Accent
                                } else {
                                    BadgeVariant::Danger
                                }
                            },
                            label: move || {
                                let url = WEBVIEW_URL_PRESETS[snap_pol_lbl.with(|st| st.selected_preset)].url;
                                webview_policy_badge_label(url).to_owned()
                            },
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: move || {
                                if snap_op_var.with(|st| st.last_error.is_some()) {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || snap_op_lbl.with(|st| st.last_op.clone()),
                        )
                    }
                }

                Text(
                    "Direct-FFI WebViewSpec (0x001B): session lifecycle, URL allowlist, load_html, history policy, post_message, async evaluate_script, and live nv.web_view table.",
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
                        "1. URL Scenario & URL Policy Guard",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Node(style: TypedStyle::row().width_pct(100.0).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        {preset_buttons}
                    }
                    Text(
                        move || WEBVIEW_URL_PRESETS[snap_url_sel.with(|st| st.selected_preset)].url.to_owned(),
                        test_id: "webview-selected-url",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || WEBVIEW_URL_PRESETS[snap_url_sum.with(|st| st.selected_preset)].summary.to_owned(),
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(11.0).color(t.text.secondary)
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
                        "2. Direct-FFI Control Plane & nv.web_view Table Controls",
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
                            on_press: move |()| query_webview_capabilities(&host_caps, &snap_caps, "Capabilities"),
                        ) {
                            Text("Capabilities")
                        }
                        Button(
                            test_id: "btn-create-session",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| create_webview_session(&host_create, &snap_create),
                        ) {
                            Text("Create Session")
                        }
                        Button(
                            test_id: "btn-navigate",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| navigate_selected_url(&host_nav, &snap_nav),
                        ) {
                            Text("Navigate")
                        }
                        Button(
                            test_id: "btn-load-html",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| load_demo_html(&host_html, &snap_html),
                        ) {
                            Text("Load HTML")
                        }
                        Button(
                            test_id: "btn-go-back",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| webview_go_back(&host_back, &snap_back),
                        ) {
                            Text("Back")
                        }
                        Button(
                            test_id: "btn-go-forward",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| webview_go_forward(&host_fwd, &snap_fwd),
                        ) {
                            Text("Forward")
                        }
                        Button(
                            test_id: "btn-toggle-bf",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| toggle_back_forward_policy(&host_bf, &snap_bf),
                        ) {
                            Text(move || {
                                let allowed = snap_bf_lbl.with(|st| st.allows_back_forward);
                                format!("Back/Fwd: {}", if allowed { "ON" } else { "OFF" })
                            })
                        }
                        Button(
                            test_id: "btn-refresh-nav",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| refresh_webview_telemetry(&host_refresh, &snap_refresh),
                        ) {
                            Text("Refresh Nav")
                        }
                        Button(
                            test_id: "btn-post-message",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| send_webview_post_message(&host_post, &snap_post),
                        ) {
                            Text("Post Message")
                        }
                        Button(
                            test_id: "btn-eval-script",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| trigger_evaluate_script(&host_eval, &snap_eval, &shared_eval),
                        ) {
                            Text("Evaluate Script")
                        }
                        Button(
                            test_id: "btn-toggle-scrollable",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                snap_scroll_btn.with_mut(|st| {
                                    st.scrollable = !st.scrollable;
                                    st.last_op = "Toggled Scrollable".to_owned();
                                    st.last_error = None;
                                });
                            },
                        ) {
                            Text(move || {
                                let s = snap_scroll_lbl.with(|st| st.scrollable);
                                format!("Scrollable: {}", if s { "ON" } else { "OFF" })
                            })
                        }
                        Button(
                            test_id: "btn-close-session",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Destructive,
                            on_press: move |()| close_webview_session(&host_close, &snap_close),
                        ) {
                            Text("Close Session")
                        }
                    }
                }

                Node(
                    test_id: "webview-surface-node",
                    with: webview_modifier,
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
                    test_id: "webview-inspector-card",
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
                        move || format_webview_capabilities(snap_caps_txt.with(|st| st.capabilities)),
                        test_id: "webview-capabilities-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || format_webview_nav_state(snap_nav_txt.with(|st| st.nav_state)),
                        test_id: "webview-nav-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || {
                            snap_cur_url.with(|st| {
                                if st.current_url.is_empty() {
                                    "Current URL: (none)".to_owned()
                                } else {
                                    format!("Current URL: {}", st.current_url)
                                }
                            })
                        },
                        test_id: "webview-current-url-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || {
                            snap_eval_txt.with(|st| match st.last_eval_result.as_deref() {
                                Some(val) => format!("Eval Result: {val}"),
                                None => "Eval Result: (none)".to_owned(),
                            })
                        },
                        test_id: "webview-eval-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || {
                            snap_msg_txt.with(|st| {
                                format!(
                                    "Posted Messages: {} | Push Events: {} | Last Event: {}",
                                    st.posted_messages, st.event_count, st.last_event
                                )
                            })
                        },
                        test_id: "webview-events-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || {
                            snap_ev_txt.with(|st| format!("Last Op: {}", st.last_op))
                        },
                        test_id: "webview-op-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(11.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || {
                            snap_err_txt.with(|st| match st.last_error.as_deref() {
                                Some(err) => format!("Error: {err}"),
                                None => "Error: none".to_owned(),
                            })
                        },
                        test_id: "webview-error-readout",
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
