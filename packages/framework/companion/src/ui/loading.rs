//! Host-owned progress UI while a guest is fetched and prepared off the UI thread.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{SharedSignal, use_shared_signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_ui::{AppShell, ButtonVariant, Col, NativeButton, use_theme};
use nativeview_view::{AriaProps, View, component, view};

use crate::controller::{CompanionCommand, CompanionController};

#[component]
pub(super) fn LoadingView(controller: Arc<CompanionController>, ready: SharedSignal<bool>) -> impl View {
    let ready = use_shared_signal(&ready);
    view! {
        AppShell {
            Col(nv_style: move || {
                let theme = use_theme();
                TypedStyle::col()
                    .flex_grow(1.0)
                    .align(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .gap(theme.spacing.md)
                    .padding(theme.spacing.lg)
            }) {
                {
                    nativeview_view::Text(move || if ready.get() { "Starting app…" } else { "Loading app…" })
                        .test_id("companion-loading-status")
                        .aria(AriaProps::new().role(AriaRole::Status).live(AriaLive::Polite))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.heading.size)
                                .color(theme.text.primary)
                        })
                }
                NativeButton(
                    label: "Cancel",
                    variant: ButtonVariant::Secondary,
                    test_id: "companion-loading-cancel",
                    nv_style: TypedStyle::new().min_height_px(44.0),
                    on_press: move |()| controller.enqueue_command(CompanionCommand::GoHome),
                )
            }
        }
    }
}
