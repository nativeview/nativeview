//! Interactive `view!` UI for the standalone `nativeview-web-auth` showcase.

use nativeview_abi::{EdgeInsets, FlexAlign, FlexJustify};
use nativeview_app::use_direct_host;
use nativeview_interop::traits::{use_trait, SafeAreaInsets};
use nativeview_reactive::{create_effect, SharedSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, OverflowWrap, ScrollAxes};
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, ScrollProps, View};

use crate::actions::{
    trigger_cancel_session, trigger_check_can_authenticate, trigger_sign_in,
};
use crate::state::{
    default_browser_auth_url, SessionPhase, WebAuthSnapshot, AUTH_URL_PRESETS, SCHEME_PRESETS,
};

/// Root interactive `view!` component exercising `DirectWebAuthClient` availability probing,
/// URL/scheme selection, ephemeral toggle, sign-in, cancellation, and live callback readout.
#[component]
pub fn WebAuthShowcaseApp() -> impl View {
    let host = use_direct_host();
    let shared_snap = SharedSignal::new(WebAuthSnapshot::default());
    let snap = shared_snap.subscribe();

    // Probe initial `can_authenticate()` status on mount and whenever the Direct-FFI host binds/rebinds.
    let host_init = host.clone();
    let snap_init = snap.clone();
    create_effect(move || {
        if host_init.env().is_some() {
            trigger_check_can_authenticate(&host_init, &snap_init);
        }
    });

    let url_buttons: Vec<AnyView> = AUTH_URL_PRESETS
        .into_iter()
        .map(|preset| {
            let snap_btn = snap.clone();
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| {
                        let resolved = match preset.test_id {
                            "preset-url-loopback" => default_browser_auth_url("approve"),
                            "preset-url-cancel" => default_browser_auth_url("cancel"),
                            _ => preset.url.to_owned(),
                        };
                        snap_btn.with_mut(|cur| {
                            cur.auth_url = resolved;
                            cur.callback_scheme = preset.suggested_scheme.to_owned();
                            cur.last_op = format!("URL: {}", preset.label);
                            cur.last_error = None;
                        });
                    },
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let scheme_buttons: Vec<AnyView> = SCHEME_PRESETS
        .into_iter()
        .map(|preset| {
            let snap_btn = snap.clone();
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Outline,
                    on_press: move |()| {
                        snap_btn.with_mut(|cur| {
                            cur.callback_scheme = preset.scheme.to_owned();
                            cur.last_op = format!("Scheme: {}", preset.scheme);
                            cur.last_error = None;
                        });
                    },
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let host_check = host.clone();
    let snap_check = snap.clone();
    let host_signin = host.clone();
    let snap_signin = snap.clone();
    let shared_signin = shared_snap.clone();
    let host_cancel = host.clone();
    let snap_cancel = snap.clone();

    let snap_theme = snap.clone();
    let snap_theme_btn = snap.clone();
    let snap_theme_lbl = snap.clone();
    let snap_ephem_btn = snap.clone();
    let snap_ephem_lbl = snap.clone();
    let snap_can_var = snap.clone();
    let snap_can_lbl = snap.clone();
    let snap_phase_var = snap.clone();
    let snap_phase_lbl = snap.clone();
    let snap_op_var = snap.clone();
    let snap_op_lbl = snap.clone();
    let snap_url_readout = snap.clone();
    let snap_scheme_readout = snap.clone();
    let snap_outcome_readout = snap.clone();
    let snap_callback_readout = snap.clone();
    let snap_params_readout = snap.clone();
    let snap_status_readout = snap.clone();

    view! {
        ThemeProvider(theme: move || {
            let appearance = if snap_theme.with(|s| s.dark_mode) {
                Appearance::DARK
            } else {
                Appearance::LIGHT
            };
            ThemeConfig::new(AppBrand::Default).resolve(appearance)
        }) {
            Node(
                test_id: "web-auth-showcase-root",
                with: ScrollProps::new().axes(ScrollAxes::Vertical),
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .bg(theme.surface.base)
                },
            ) {
                Node(
                    style: move || {
                        let safe = use_trait::<SafeAreaInsets>();
                        let insets = EdgeInsets {
                            top: 16.0 + safe.top,
                            right: 16.0 + safe.right,
                            bottom: 24.0 + safe.bottom,
                            left: 16.0 + safe.left,
                        };
                        TypedStyle::col()
                            .width_pct(100.0)
                            .max_width_px(740.0)
                            .padding_insets(insets)
                            .gap(12.0)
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
                        "NativeView WebAuth Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(18.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-can-auth",
                            variant: move || {
                                snap_can_var.with(|s| match s.can_authenticate {
                                    Some(true) => BadgeVariant::Success,
                                    Some(false) => BadgeVariant::Warning,
                                    None => BadgeVariant::Neutral,
                                })
                            },
                            label: move || snap_can_lbl.with(|s| s.availability_label().to_owned()),
                        )
                        Badge(
                            test_id: "badge-session-state",
                            variant: move || {
                                snap_phase_var.with(|s| match s.phase {
                                    SessionPhase::Completed => BadgeVariant::Success,
                                    SessionPhase::Pending => BadgeVariant::Accent,
                                    SessionPhase::Cancelled | SessionPhase::Error => {
                                        BadgeVariant::Warning
                                    }
                                    SessionPhase::Idle => BadgeVariant::Neutral,
                                })
                            },
                            label: move || snap_phase_lbl.with(|s| s.phase_label().to_owned()),
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: move || {
                                if snap_op_var.with(|s| s.last_error.is_some()) {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || snap_op_lbl.with(|s| s.last_op.clone()),
                        )
                    }
                }

                Text(
                    "Browser OAuth / SSO authentication over Direct-FFI: configure authorization URL, callback scheme, and ephemeral session mode, then launch or cancel a live browser auth session.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(12.0)
                    },
                )

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Authorization Request Configuration",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Text(
                        move || snap_url_readout.with(|s| format!("Auth URL: {}", s.auth_url)),
                        test_id: "auth-url-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(11.0)
                                .overflow_wrap(OverflowWrap::BreakWord)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        {url_buttons}
                    }
                    Text(
                        move || {
                            snap_scheme_readout.with(|s| {
                                format!(
                                    "Callback Scheme: {} · Ephemeral Session: {}",
                                    s.callback_scheme,
                                    if s.ephemeral_session { "enabled" } else { "disabled" }
                                )
                            })
                        },
                        test_id: "callback-scheme-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(11.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        {scheme_buttons}
                        Button(
                            test_id: "toggle-ephemeral",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                snap_ephem_btn.with_mut(|cur| {
                                    cur.ephemeral_session = !cur.ephemeral_session;
                                    cur.last_op = if cur.ephemeral_session {
                                        "Ephemeral: On".to_owned()
                                    } else {
                                        "Ephemeral: Off".to_owned()
                                    };
                                });
                            },
                        ) {
                            Text(move || {
                                snap_ephem_lbl.with(|s| {
                                    if s.ephemeral_session {
                                        "Ephemeral: On"
                                    } else {
                                        "Ephemeral: Off"
                                    }
                                })
                            })
                        }
                        Button(
                            test_id: "toggle-theme",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                snap_theme_btn.with_mut(|cur| {
                                    cur.dark_mode = !cur.dark_mode;
                                });
                            },
                        ) {
                            Text(move || {
                                snap_theme_lbl.with(|s| {
                                    if s.dark_mode {
                                        "Theme: Dark"
                                    } else {
                                        "Theme: Light"
                                    }
                                })
                            })
                        }
                    }
                }

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Session Controls",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "action-check-can-auth",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                trigger_check_can_authenticate(&host_check, &snap_check);
                            },
                        ) {
                            Text("Check Availability")
                        }
                        Button(
                            test_id: "action-sign-in",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                trigger_sign_in(&host_signin, &snap_signin, &shared_signin);
                            },
                        ) {
                            Text("Sign in with Browser")
                        }
                        Button(
                            test_id: "action-cancel",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Destructive,
                            on_press: move |()| {
                                trigger_cancel_session(&host_cancel, &snap_cancel);
                            },
                        ) {
                            Text("Cancel")
                        }
                    }
                }

                Node(
                    test_id: "web-auth-inspector-card",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Text(
                        "Live WebAuth Inspector",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(14.0)
                        },
                    )
                    Text(
                        move || snap_outcome_readout.with(WebAuthSnapshot::outcome_summary),
                        test_id: "web-auth-outcome-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || snap_callback_readout.with(WebAuthSnapshot::callback_summary),
                        test_id: "web-auth-callback-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                                .overflow_wrap(OverflowWrap::BreakWord)
                        },
                    )
                    Text(
                        move || snap_params_readout.with(WebAuthSnapshot::params_summary),
                        test_id: "web-auth-params-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                                .overflow_wrap(OverflowWrap::BreakWord)
                        },
                    )
                    Text(
                        move || {
                            snap_status_readout.with(|s| match s.last_error.as_deref() {
                                Some(err) => format!("Status: {err}"),
                                None => "Status: OK".to_owned(),
                            })
                        },
                        test_id: "web-auth-status-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(11.0)
                                .overflow_wrap(OverflowWrap::BreakWord)
                        },
                    )
                }
                }
            }
        }
    }
}
