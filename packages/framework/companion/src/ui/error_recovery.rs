//! Host-owned error & trap recovery screen rendered when a WASM guest fails ABI validation,
//! exceeds its fuel or memory budget, or encounters a manifest/load failure.

use std::sync::Arc;

use nativeview_abi::{Dimension, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col, Row,
};
use nativeview_view::{component, view, Show, View};

use crate::controller::{CompanionCommand, CompanionController, RecoveryErrorInfo};
use crate::ui::{mono_text_style, muted_text_style};

/// Host-owned error recovery view with Reload and Exit to Companion Home actions.
#[component]
pub fn ErrorRecoveryView(
    controller: Arc<CompanionController>,
    error: RecoveryErrorInfo,
) -> impl View {
    let ctrl_reload = Arc::clone(&controller);
    let ctrl_home = Arc::clone(&controller);
    let can_reload = error.can_reload;
    let title = error.title.clone();
    let detail = error.detail.clone();
    let target_url = error.target_url.clone().unwrap_or_default();
    let has_target = error.target_url.is_some();

    let target_view = Show::new(
        move || has_target,
        move || {
            let url = target_url.clone();
            view! {
                Text(url, style: move || muted_text_style(&use_theme()))
            }
        },
    );

    let reload_btn = Show::new(
        move || can_reload,
        move || {
            let ctrl = Arc::clone(&ctrl_reload);
            view! {
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Md,
                    test_id: "companion-error-reload-btn",
                    on_press: move |()| ctrl.enqueue_command(CompanionCommand::Reload),
                ) {
                    "Reload App"
                }
            }
        },
    );

    view! {
        Node(
            test_id: "companion-error-recovery-root",
            style: move || {
                let theme = use_theme();
                TypedStyle::col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .bg(theme.surface.canvas)
                    .justify(FlexJustify::Center)
                    .align(FlexAlign::Center)
                    .padding(24.0)
            },
        ) {
            Card(
                variant: CardVariant::Elevated,
                padding: 20.0,
                gap: 14.0,
                nv_style: TypedStyle::col()
                    .width_pct(100.0)
                    .max_width(Dimension::Points(480.0)),
            ) {
                Row(nv_style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                    Badge(label: "Host Recovery", variant: BadgeVariant::Danger)
                    Text(
                        title,
                        test_id: "companion-error-title",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(18.0)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                }
                Col(nv_style: TypedStyle::col().gap(6.0)) {
                    Node {
                        Text(
                            detail,
                            test_id: "companion-error-detail",
                            style: move || mono_text_style(&use_theme()),
                        )
                    }
                    {target_view}
                }
                Row(nv_style: TypedStyle::row().gap(10.0)) {
                    {reload_btn}
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Md,
                        test_id: "companion-error-home-btn",
                        on_press: move |()| ctrl_home.enqueue_command(CompanionCommand::GoHome),
                    ) {
                        "Return to Companion Home"
                    }
                }
            }
        }
    }
}
