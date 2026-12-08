//! Interactive `view!` UI for the standalone `nativeview-share` showcase.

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

use crate::actions::{trigger_check_can_share, trigger_share};
use crate::state::{OutcomeKind, ShareSnapshot, SHARE_PRESETS};

/// Root interactive `view!` component exercising `DirectShareClient` (`can_share` & `share`)
/// across valid presets, blocked URL schemes, live outcome display, and Light/Dark themes.
#[component]
pub fn ShareShowcaseApp() -> impl View {
    let host = use_direct_host();
    let shared_snap = SharedSignal::new(ShareSnapshot::default());
    let snap = shared_snap.subscribe();

    // Probe initial capability state on mount and whenever the Direct-FFI host binds/rebinds.
    let host_init = host.clone();
    let snap_init = snap.clone();
    create_effect(move || {
        let _ = host_init.env();
        trigger_check_can_share(&host_init, &snap_init);
    });

    let preset_buttons: Vec<AnyView> = SHARE_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            let snap_btn = snap.clone();
            let variant = if preset.test_id == "preset-invalid-url" {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Secondary
            };
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: variant,
                    on_press: move |()| {
                        snap_btn.with_mut(|s| {
                            s.selected_preset = idx;
                            s.status_detail = format!("Selected preset \"{}\".", preset.button_label);
                        });
                    },
                ) {
                    Text(preset.button_label)
                }
            })
        })
        .collect();

    let host_check = host.clone();
    let snap_check = snap.clone();
    let host_share = host.clone();
    let snap_share = snap.clone();
    let shared_share = shared_snap.clone();
    let snap_reset = snap.clone();
    let snap_theme_toggle = snap.clone();

    let snap_theme = snap.clone();
    let snap_theme_lbl = snap.clone();
    let snap_cap_var = snap.clone();
    let snap_cap_lbl = snap.clone();
    let snap_out_var = snap.clone();
    let snap_out_lbl = snap.clone();
    let snap_title_preview = snap.clone();
    let snap_text_preview = snap.clone();
    let snap_url_preview = snap.clone();
    let snap_subject_preview = snap.clone();
    let snap_cap_readout = snap.clone();
    let snap_outcome_readout = snap.clone();
    let snap_counters_readout = snap.clone();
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
                test_id: "share-showcase-root",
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
                        "NativeView Share Showcase",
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
                            test_id: "badge-can-share",
                            variant: move || match snap_cap_var.with(|s| s.can_share) {
                                Some(true) => BadgeVariant::Success,
                                Some(false) => BadgeVariant::Warning,
                                None => BadgeVariant::Neutral,
                            },
                            label: move || snap_cap_lbl.with(|s| s.capability_badge_label().to_owned()),
                        )
                        Badge(
                            test_id: "badge-outcome",
                            variant: move || match snap_out_var.with(|s| s.outcome) {
                                OutcomeKind::Completed => BadgeVariant::Success,
                                OutcomeKind::Dismissed => BadgeVariant::Accent,
                                OutcomeKind::Unsupported
                                | OutcomeKind::PermissionDenied
                                | OutcomeKind::ValidationError
                                | OutcomeKind::Error => BadgeVariant::Warning,
                                OutcomeKind::Idle | OutcomeKind::Pending => BadgeVariant::Neutral,
                            },
                            label: move || snap_out_lbl.with(|s| s.outcome.label().to_owned()),
                        )
                        Button(
                            test_id: "toggle-theme",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                snap_theme_toggle.with_mut(|s| s.dark_mode = !s.dark_mode);
                            },
                        ) {
                            Text(move || {
                                if snap_theme_lbl.with(|s| s.dark_mode) {
                                    "Light Mode".to_owned()
                                } else {
                                    "Dark Mode".to_owned()
                                }
                            })
                        }
                    }
                }

                Text(
                    "Select a payload preset and invoke the platform share sheet via DirectShareClient.",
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
                        "Payload Presets",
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
                        {preset_buttons}
                    }
                    Node(
                        test_id: "share-payload-preview",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::col()
                                .width_pct(100.0)
                                .padding(10.0)
                                .gap(4.0)
                                .radius(8.0)
                                .border(1.0, theme.border.default)
                                .bg(theme.surface.sunken)
                        },
                    ) {
                        Text(
                            move || {
                                let p = snap_title_preview.with(ShareSnapshot::active_preset);
                                format!("Title: {}", p.title.unwrap_or("(none)"))
                            },
                            test_id: "preview-title",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new().color(theme.text.primary).font_size(12.0)
                            },
                        )
                        Text(
                            move || {
                                let p = snap_text_preview.with(ShareSnapshot::active_preset);
                                format!("Text: {}", p.text.unwrap_or("(none)"))
                            },
                            test_id: "preview-text",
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
                                let p = snap_url_preview.with(ShareSnapshot::active_preset);
                                format!("URL: {}", p.url.unwrap_or("(none)"))
                            },
                            test_id: "preview-url",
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
                                let p = snap_subject_preview.with(ShareSnapshot::active_preset);
                                format!("Subject: {}", p.subject.unwrap_or("(none)"))
                            },
                            test_id: "preview-subject",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new().color(theme.text.secondary).font_size(12.0)
                            },
                        )
                    }
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "action-share",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                trigger_share(&host_share, &snap_share, &shared_share);
                            },
                        ) {
                            Text("Share via OS Sheet")
                        }
                        Button(
                            test_id: "action-check-can-share",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| trigger_check_can_share(&host_check, &snap_check),
                        ) {
                            Text("Check can_share()")
                        }
                        Button(
                            test_id: "action-reset",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                snap_reset.with_mut(|s| {
                                    s.outcome = OutcomeKind::Idle;
                                    s.activity_type = None;
                                    s.attempts = 0;
                                    s.completed = 0;
                                    s.dismissed = 0;
                                    s.status_detail = "Inspector reset.".to_owned();
                                });
                            },
                        ) {
                            Text("Reset")
                        }
                    }
                }

                Node(
                    test_id: "share-inspector-card",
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
                        "Live Share Outcome",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(14.0)
                        },
                    )
                    Text(
                        move || {
                            snap_cap_readout.with(|s| match s.can_share {
                                Some(true) => "Capability: Available".to_owned(),
                                Some(false) => "Capability: Unavailable".to_owned(),
                                None => "Capability: Unchecked".to_owned(),
                            })
                        },
                        test_id: "share-capability-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new().color(theme.text.primary).font_size(12.0)
                        },
                    )
                    Text(
                        move || snap_outcome_readout.with(ShareSnapshot::outcome_summary),
                        test_id: "share-outcome-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(12.0)
                                .overflow_wrap(OverflowWrap::BreakWord)
                        },
                    )
                    Text(
                        move || snap_counters_readout.with(ShareSnapshot::counters_summary),
                        test_id: "share-counters-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new().color(theme.text.secondary).font_size(12.0)
                        },
                    )
                    Text(
                        move || snap_status_readout.with(|s| format!("Status: {}", s.status_detail)),
                        test_id: "share-status-readout",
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
