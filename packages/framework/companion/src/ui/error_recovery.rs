//! Host-owned recovery screen for guest traps and load failures.

use std::sync::Arc;

use nativeview_abi::{Dimension, FlexAlign};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, OverflowWrap, ScrollAxes, WhiteSpace};
use nativeview_ui::{AppShell, Button, ButtonSize, ButtonVariant, Col, ScaledRow, use_theme};
use nativeview_view::{AriaProps, ModifierList, ScrollProps, Show, View, component, view};

use crate::controller::{CompanionCommand, CompanionController, RecoveryErrorInfo};
use crate::ui::clipboard::{clipboard_status, use_copy_text};

/// Host-owned error recovery with clipboard, retry, and home actions.
#[component]
pub fn ErrorRecoveryView(
    controller: Arc<CompanionController>,
    error: RecoveryErrorInfo,
) -> impl View {
    let RecoveryErrorInfo {
        title,
        detail,
        target_url,
        can_reload,
        ..
    } = error;
    let report = match &target_url {
        Some(url) => format!("{title}\n\n{detail}\n\nURL: {url}"),
        None => format!("{title}\n\n{detail}"),
    };
    let copy_text = use_copy_text();
    let copy_status = LocalSignal::new("");
    let status = clipboard_status(copy_status, "companion-error-copy-feedback");
    let retry_controller = Arc::clone(&controller);
    let touch_target = || TypedStyle::new().min_height_px(44.0);

    let retry = Show::new(
        move || can_reload,
        move || {
            let controller = Arc::clone(&retry_controller);
            view! {
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    nv_style: touch_target(),
                    accessibility_label: "Retry",
                    test_id: "companion-error-reload-btn",
                    on_press: move |()| controller.enqueue_command(CompanionCommand::Reload),
                ) {
                    "Retry"
                }
            }
        },
    );
    let target = target_url.map(|url| {
        view! {
            Text(
                url,
                test_id: "companion-error-url",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .color(theme.text.secondary)
                        .overflow_wrap(OverflowWrap::Anywhere)
                },
            )
        }
    });

    view! {
        AppShell(test_id: "companion-error-recovery-root") {
            Col(
                with: ModifierList::new().with(ScrollProps::new().axes(ScrollAxes::Vertical)),
                nv_style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .flex_grow(1.0)
                        .min_height_px(0.0)
                        .padding_xy(theme.spacing.lg, theme.spacing.xl)
                        .align(FlexAlign::Center)
                },
            ) {
                Col(
                    nv_style: move || TypedStyle::col()
                        .width_pct(100.0)
                        .max_width(Dimension::Points(520.0))
                        .flex_shrink(0.0)
                        .gap(use_theme().spacing.md),
                ) {
                    {
                        nativeview_view::Text(title)
                            .test_id("companion-error-title")
                            .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                            .style(move || {
                                let theme = use_theme();
                                let heading = theme.typography.heading;
                                TypedStyle::new()
                                    .font_size(heading.size)
                                    .font_weight(heading.weight)
                                    .line_height_ratio(heading.line_height)
                                    .color(theme.text.primary)
                                    .overflow_wrap(OverflowWrap::Anywhere)
                            })
                    }
                    ScaledRow(justify: "flex-start", stacked_align: FlexAlign::FlexStart) {
                        Button(
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            nv_style: touch_target(),
                            accessibility_label: "Copy error",
                            test_id: "companion-error-copy-btn",
                            on_press: move |()| {
                                let message = if copy_text(&report) {
                                    "Error copied to clipboard."
                                } else {
                                    "Couldn’t copy error to clipboard."
                                };
                                copy_status.set(message);
                            },
                        ) {
                            "Copy error"
                        }
                        {retry}
                        Button(
                            variant: if can_reload { ButtonVariant::Ghost } else { ButtonVariant::Primary },
                            size: ButtonSize::Sm,
                            nv_style: touch_target(),
                            accessibility_label: "Home",
                            test_id: "companion-error-home-btn",
                            on_press: move |()| controller.enqueue_command(CompanionCommand::GoHome),
                        ) {
                            "Home"
                        }
                    }
                    {status}
                    Col {
                        {target}
                        Text(
                            detail,
                            test_id: "companion-error-detail",
                            style: move || {
                                let theme = use_theme();
                                let body = theme.typography.body;
                                TypedStyle::new()
                                    .font_size(body.size)
                                    .line_height_ratio(body.line_height)
                                    .color(theme.text.primary)
                                    .white_space(WhiteSpace::PreWrap)
                                    .overflow_wrap(OverflowWrap::Anywhere)
                            },
                        )
                    }
                }
            }
        }
    }
}
