//! Permissions & Storage Inspector section rendered inside [`crate::ui::CompanionLauncherApp`].

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_guest_wasm::{Capability, PermissionDecision};
use nativeview_reactive::{use_shared_signal, SharedSignalHandle};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col, Row,
    Switch,
};
use nativeview_view::{component, view, For, Show, View};

use crate::controller::CompanionController;
use crate::storage::format_byte_size;
use crate::ui::{muted_text_style, section_heading_style};

fn capability_label(cap: Capability) -> &'static str {
    match cap {
        Capability::Camera => "Camera",
        Capability::Microphone => "Microphone",
        Capability::Notifications => "Notifications",
        Capability::WebView => "WebView",
        Capability::ClipboardRead => "Clipboard Read",
        Capability::HttpCrossOrigin => "Cross-Origin HTTP",
    }
}

/// Lists visited origins, cached `.wasm` and storage footprints, per-capability toggles, and
/// "Clear Origin Data".
#[component]
pub fn PermissionsInspector(
    controller: Arc<CompanionController>,
    focus_nonce: SharedSignalHandle<u64>,
) -> impl View {
    let rev = use_shared_signal(controller.state_revision());
    let ctrl_empty = Arc::clone(&controller);
    let ctrl_list = Arc::clone(&controller);

    let inspector_badge = Show::new(
        move || focus_nonce.get() > 0,
        move || {
            view! {
                Badge(label: "Inspector", variant: BadgeVariant::Accent, subtle: true)
            }
        },
    );

    let rev_empty = rev.clone();
    let empty_origins = Show::new(
        move || {
            let _ = rev_empty.get();
            !ctrl_empty.has_known_origins()
        },
        move || {
            view! {
                Text(
                    "No visited origins recorded. Origin caches and permissions appear here after launching an app.",
                    test_id: "companion-origins-empty",
                    style: move || muted_text_style(&use_theme()),
                )
            }
        },
    );

    let origin_rows = For::new(
        move || {
            let _ = rev.get();
            ctrl_list.list_origins_cached()
        },
        |item| item.origin_id.as_hex().to_owned(),
        move |item_sig| {
            let item_origin = item_sig.get().origin_id;
            let ctrl_clear = Arc::clone(&controller);
            let ctrl_toggles = Arc::clone(&controller);
            let clear_origin = item_origin.clone();
            let clear_tid = format!("companion-clear-origin-{}", item_origin.as_hex());

            let cap_switches = For::new(
                move || Capability::ALL.to_vec(),
                |cap| cap.as_str(),
                move |cap_sig| {
                    let cap = cap_sig.get();
                    let origin_for_set = item_origin.clone();
                    let ctrl_cap = Arc::clone(&ctrl_toggles);
                    let tid = format!(
                        "companion-perm-{}-{}",
                        item_origin.as_hex(),
                        cap.as_str()
                    );
                    view! {
                        Switch(
                            checked: move || {
                                item_sig
                                    .get()
                                    .permissions
                                    .get(&cap)
                                    .copied()
                                    .unwrap_or(PermissionDecision::Prompt)
                                    == PermissionDecision::Granted
                            },
                            label: capability_label(cap),
                            test_id: tid,
                            on_change: move |granted: bool| {
                                let decision = if granted {
                                    PermissionDecision::Granted
                                } else {
                                    PermissionDecision::Denied
                                };
                                ctrl_cap.set_permission(&origin_for_set, cap, decision);
                            },
                        )
                    }
                },
            );

            view! {
                Card(variant: CardVariant::Outlined, padding: 14.0, gap: 10.0) {
                    Row(
                        nv_style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify(FlexJustify::SpaceBetween)
                            .align(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Col(nv_style: TypedStyle::col().flex_grow(1.0).gap(2.0)) {
                            Text(
                                move || item_sig.get().name,
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                },
                            )
                            Text(
                                move || item_sig.get().canonical_origin,
                                style: move || muted_text_style(&use_theme()),
                            )
                            Text(
                                move || {
                                    let it = item_sig.get();
                                    format!(
                                        "WASM {} · Storage {} · {} secret(s)",
                                        format_byte_size(it.cached_wasm_bytes),
                                        format_byte_size(it.storage_bytes),
                                        it.secure_key_count
                                    )
                                },
                                style: move || muted_text_style(&use_theme()),
                            )
                        }
                        Button(
                            variant: ButtonVariant::Destructive,
                            size: ButtonSize::Sm,
                            test_id: clear_tid,
                            on_press: move |()| {
                                let _ = ctrl_clear.clear_origin_data_async(&clear_origin);
                            },
                        ) {
                            "Clear Origin Data"
                        }
                    }

                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(12.0),
                    ) {
                        { cap_switches }
                    }
                }
            }
        },
    );

    view! {
        Col(
            test_id: "companion-permissions-inspector",
            nv_style: TypedStyle::col().width_pct(100.0).gap(10.0),
        ) {
            Row(
                nv_style: TypedStyle::row()
                    .width_pct(100.0)
                    .justify(FlexJustify::SpaceBetween)
                    .align(FlexAlign::Center),
            ) {
                Node {
                    Text(
                        "Permissions & Storage",
                        style: move || section_heading_style(&use_theme()),
                    )
                }
                {inspector_badge}
            }
            {empty_origins}
            {origin_rows}
        }
    }
}
