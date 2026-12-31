//! Companion Home Launcher view (`CompanionLauncherApp`): URL / Pair input bar, QR scanner
//! toggle, Featured Showcase cards, Recent Apps & Dev Sessions, and Permissions Inspector.

use std::sync::Arc;

use nativeview_abi::{Dimension, EdgeInsets, FlexAlign, FlexJustify};
use nativeview_reactive::{use_shared_signal, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, ScrollAxes};
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col,
    Input, Row,
};
use nativeview_view::{component, use_safe_area_insets, view, For, ScrollProps, Show, View};

use crate::controller::{CompanionCommand, CompanionController};
use crate::storage::format_byte_size;
use crate::ui::permissions::PermissionsInspector;
use crate::ui::qr_scanner::QrScannerPanel;
use crate::ui::{muted_text_style, section_heading_style, FEATURED_SHOWCASE};
use crate::uri::CompanionUri;

/// Root home screen for Native View Companion.
#[component]
pub fn CompanionLauncherApp(controller: Arc<CompanionController>) -> impl View {
    let url_input = LocalSignal::new(String::new());
    let input_error = LocalSignal::new(Option::<String>::None);
    let qr_open = LocalSignal::new(false);
    let rev = use_shared_signal(controller.state_revision());
    let perm_focus = use_shared_signal(controller.permissions_focus_nonce());

    let submit_uri = {
        let ctrl = Arc::clone(&controller);
        move |raw: String| {
            let trimmed = raw.trim().to_owned();
            if trimmed.is_empty() {
                input_error.set(Some("Enter an https://, nv://open, or nv://pair URI.".into()));
                return;
            }
            if let Err(err) = CompanionUri::parse(&trimmed, ctrl.allow_local_dev()) {
                input_error.set(Some(err.to_string()));
                return;
            }
            input_error.set(None);
            ctrl.enqueue_command(CompanionCommand::OpenUri(trimmed));
        }
    };

    let submit_from_input = submit_uri.clone();
    let submit_from_btn = submit_uri;
    let ctrl_qr = Arc::clone(&controller);
    let ctrl_featured = Arc::clone(&controller);
    let ctrl_recent_apps = Arc::clone(&controller);
    let ctrl_recent_pairs = Arc::clone(&controller);
    let ctrl_perms = Arc::clone(&controller);

    let url_error_banner = Show::new(
        move || input_error.get().is_some(),
        move || {
            view! {
                Text(
                    move || input_error.get().unwrap_or_default(),
                    test_id: "companion-url-error",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .color(theme.status.danger.text)
                    },
                )
            }
        },
    );

    let qr_section = Show::new(
        move || qr_open.get(),
        move || {
            let ctrl = Arc::clone(&ctrl_qr);
            view! {
                QrScannerPanel(
                    controller: ctrl,
                    on_close: move |()| qr_open.set(false),
                )
            }
        },
    );

    let featured_cards = For::new(
        move || FEATURED_SHOWCASE.to_vec(),
        |item| item.id,
        move |item_sig| {
            let item = item_sig.get();
            let ctrl = Arc::clone(&ctrl_featured);
            let target = item.url.to_owned();
            let tid = format!("companion-featured-{}", item.id);
            view! {
                Card(
                    variant: CardVariant::Outlined,
                    padding: 14.0,
                    gap: 8.0,
                    nv_style: TypedStyle::col()
                        .min_width(Dimension::Points(220.0))
                        .flex_grow(1.0),
                ) {
                    Row(
                        nv_style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify(FlexJustify::SpaceBetween)
                            .align(FlexAlign::Center),
                    ) {
                        Text(
                            item.title,
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(14.0)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            },
                        )
                        Badge(label: item.category, variant: BadgeVariant::Neutral, subtle: true)
                    }
                    Text(
                        item.subtitle,
                        style: move || muted_text_style(&use_theme()),
                    )
                    Button(
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        test_id: tid,
                        on_press: move |()| {
                            ctrl.enqueue_command(CompanionCommand::OpenUri(target.clone()));
                        },
                    ) {
                        "Launch"
                    }
                }
            }
        },
    );

    view! {
        Node(
            test_id: "companion-launcher-root",
            with: ScrollProps::new().axes(ScrollAxes::Vertical),
            style: move || {
                let theme = use_theme();
                let safe = use_safe_area_insets();
                TypedStyle::col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .bg(theme.surface.canvas)
                    .padding_insets(EdgeInsets {
                        top: 20.0 + safe.top,
                        right: 20.0 + safe.right,
                        bottom: 20.0 + safe.bottom,
                        left: 20.0 + safe.left,
                    })
                    .gap(20.0)
            },
        ) {
            // Top Header
            Row(
                nv_style: TypedStyle::row()
                    .width_pct(100.0)
                    .justify(FlexJustify::SpaceBetween)
                    .align(FlexAlign::Center)
                    .gap(12.0),
            ) {
                Col(nv_style: TypedStyle::col().gap(4.0)) {
                    Text(
                        "Native View Companion",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(22.0)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                    Text(
                        "Open any nativeview.org URL or pair with cargo nv dev",
                        style: move || muted_text_style(&use_theme()),
                    )
                }
                Badge(
                    label: move || {
                        let _ = rev.get();
                        if controller.allow_local_dev() {
                            "Local Dev Enabled"
                        } else {
                            "Sandbox Active"
                        }
                    },
                    variant: BadgeVariant::Accent,
                    subtle: true,
                    test_id: "companion-mode-badge",
                )
            }

            // URL / Pair Bar + QR Toggle
            Card(variant: CardVariant::Elevated, padding: 16.0, gap: 12.0) {
                Row(
                    nv_style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .gap(10.0),
                ) {
                    Node(style: TypedStyle::col().flex_grow(1.0)) {
                        Input(
                            value: move || url_input.get(),
                            placeholder: "https://nativeview.org/docs or nv://pair?...",
                            test_id: "companion-url-input",
                            accessibility_label: "Companion URL or Pair URI",
                            on_change: move |v: String| {
                                url_input.set(v);
                                if input_error.get().is_some() {
                                    input_error.set(None);
                                }
                            },
                            on_submit: move |v: String| submit_from_input(v),
                        )
                    }
                    Button(
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Md,
                        test_id: "companion-open-btn",
                        on_press: move |()| submit_from_btn(url_input.get()),
                    ) {
                        "Open"
                    }
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Md,
                        test_id: "companion-qr-toggle-btn",
                        on_press: move |()| qr_open.set(!qr_open.get()),
                    ) {
                        Text(move || if qr_open.get() { "Close QR" } else { "Scan QR" })
                    }
                }
                { url_error_banner }
            }

            // Inline QR Scanner Panel
            { qr_section }

            // Featured Showcase
            Col(nv_style: TypedStyle::col().width_pct(100.0).gap(10.0)) {
                Text(
                    "Featured Showcase",
                    style: move || section_heading_style(&use_theme()),
                )
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0),
                ) {
                    { featured_cards }
                }
            }

            // Recent Apps & Local Dev Sessions
            RecentSessionsSection(
                apps_controller: ctrl_recent_apps,
                pairs_controller: ctrl_recent_pairs,
            )

            // Permissions & Storage Inspector
            PermissionsInspector(
                controller: ctrl_perms,
                focus_nonce: perm_focus,
            )
        }
    }
}

#[component]
fn RecentSessionsSection(
    apps_controller: Arc<CompanionController>,
    pairs_controller: Arc<CompanionController>,
) -> impl View {
    let rev = use_shared_signal(apps_controller.state_revision());
    let apps_for_list = Arc::clone(&apps_controller);
    let apps_for_empty = Arc::clone(&apps_controller);
    let pairs_for_list = Arc::clone(&pairs_controller);
    let pairs_for_empty = Arc::clone(&pairs_controller);

    let rev_apps_empty = rev.clone();
    let apps_empty_view = Show::new(
        move || {
            let _ = rev_apps_empty.get();
            apps_for_empty.recent_apps().is_empty()
        },
        move || {
            view! {
                Text(
                    "No recent apps yet. Open an https:// URL or tap a Featured Showcase item.",
                    test_id: "companion-recent-apps-empty",
                    style: move || muted_text_style(&use_theme()),
                )
            }
        },
    );

    let rev_apps_list = rev.clone();
    let apps_list_view = For::new(
        move || {
            let _ = rev_apps_list.get();
            apps_for_list.recent_apps()
        },
        |entry| entry.url.clone(),
        move |entry_sig| {
            let entry_url = entry_sig.get().url;
            let open_ctrl = Arc::clone(&apps_controller);
            let del_ctrl = Arc::clone(&apps_controller);
            let open_url = entry_url.clone();
            let del_url = entry_url;
            view! {
                Card(variant: CardVariant::Outlined, padding: 12.0, gap: 6.0) {
                    Row(
                        nv_style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify(FlexJustify::SpaceBetween)
                            .align(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Col(nv_style: TypedStyle::col().flex_grow(1.0).gap(2.0)) {
                            Text(
                                move || entry_sig.get().name,
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                },
                            )
                            Text(
                                move || {
                                    let e = entry_sig.get();
                                    format!("{} · {}", e.url, format_byte_size(e.wasm_size_bytes))
                                },
                                style: move || muted_text_style(&use_theme()),
                            )
                        }
                        Row(nv_style: TypedStyle::row().gap(6.0)) {
                            Button(
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    open_ctrl.enqueue_command(CompanionCommand::OpenUri(open_url.clone()));
                                },
                            ) {
                                "Open"
                            }
                            Button(
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    let _ = del_ctrl.remove_recent_app(&del_url);
                                },
                            ) {
                                "Remove"
                            }
                        }
                    }
                }
            }
        },
    );

    let rev_pairs_empty = rev.clone();
    let pairs_empty_view = Show::new(
        move || {
            let _ = rev_pairs_empty.get();
            pairs_for_empty.recent_pairs().is_empty()
        },
        move || {
            view! {
                Text(
                    "Scan a cargo nv dev QR code or paste an nv://pair URI to live-reload.",
                    test_id: "companion-recent-pairs-empty",
                    style: move || muted_text_style(&use_theme()),
                )
            }
        },
    );

    let pairs_list_view = For::new(
        move || {
            let _ = rev.get();
            pairs_for_list.recent_pairs()
        },
        |entry| entry.uri.clone(),
        move |entry_sig| {
            let entry_uri = entry_sig.get().uri;
            let open_ctrl = Arc::clone(&pairs_controller);
            let del_ctrl = Arc::clone(&pairs_controller);
            let open_uri = entry_uri.clone();
            let del_uri = entry_uri;
            view! {
                Card(variant: CardVariant::Outlined, padding: 12.0, gap: 6.0) {
                    Row(
                        nv_style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify(FlexJustify::SpaceBetween)
                            .align(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Col(nv_style: TypedStyle::col().flex_grow(1.0).gap(2.0)) {
                            Text(
                                move || entry_sig.get().label,
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                },
                            )
                            Text(
                                move || {
                                    let e = entry_sig.get();
                                    format!("QUIC {} · WSS {}", e.quic_port, e.wss_port)
                                },
                                style: move || muted_text_style(&use_theme()),
                            )
                        }
                        Row(nv_style: TypedStyle::row().gap(6.0)) {
                            Button(
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    open_ctrl.enqueue_command(CompanionCommand::OpenUri(open_uri.clone()));
                                },
                            ) {
                                "Connect"
                            }
                            Button(
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    let _ = del_ctrl.remove_recent_pair(&del_uri);
                                },
                            ) {
                                "Remove"
                            }
                        }
                    }
                }
            }
        },
    );

    view! {
        Col(nv_style: TypedStyle::col().width_pct(100.0).gap(16.0)) {
            Col(nv_style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
                Row(nv_style: TypedStyle::row().width_pct(100.0)) {
                    Text(
                        "Recent Apps",
                        style: move || section_heading_style(&use_theme()),
                    )
                }
                {apps_empty_view}
                {apps_list_view}
            }
            Col(nv_style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
                Row(nv_style: TypedStyle::row().width_pct(100.0)) {
                    Text(
                        "Local Dev Servers",
                        style: move || section_heading_style(&use_theme()),
                    )
                }
                {pairs_empty_view}
                {pairs_list_view}
            }
        }
    }
}
