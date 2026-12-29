//! `module-app-lifecycle`: inspect live `AppState` / `VisibilityState` and toggle an RAII
//! unsaved-work `beforeunload` guard via `DirectAppLifecycleClient`.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify, NvModStatus};
use nativeview_app::{try_use_direct_host, use_direct_event};
use nativeview_app_lifecycle::{
    AppState, DirectAppLifecycleClient, LifecycleSnapshot, NV_MOD_APP_LIFECYCLE_EVENT_STATE_CHANGED,
    NV_MOD_APP_LIFECYCLE_SERVICE_ID, VisibilityState, decode_app_lifecycle_state_changed,
};
use nativeview_reactive::{LocalSignal, create_effect, on_cleanup};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

fn read_snapshot() -> Option<LifecycleSnapshot> {
    let host = try_use_direct_host()?;
    let client = host.client::<DirectAppLifecycleClient>()?;
    client.state().ok()
}

fn describe_lifecycle_error(status: NvModStatus) -> &'static str {
    match status {
        NvModStatus::Unsupported => "unsupported on this host",
        NvModStatus::PermissionDenied => "permission denied",
        NvModStatus::InvalidArg => "invalid guard configuration",
        _ => "request failed",
    }
}

#[component]
pub fn UnsavedDraftGuard() -> impl View {
    let guard_id = LocalSignal::new(None::<u64>);
    let snapshot = LocalSignal::new(None::<LifecycleSnapshot>);
    let status = LocalSignal::new("Draft saved — page can close or enter back/forward cache.".to_owned());

    // Bind initial host snapshot after mount so SSR and initial hydration emit identical markup.
    create_effect(move || {
        if let Some(host) = try_use_direct_host() {
            let _ = host.binding_revision();
            if let Some(client) = host.client::<DirectAppLifecycleClient>()
                && let Ok(snap) = client.state()
            {
                snapshot.set(Some(snap));
            }
        }
    });

    use_direct_event(
        NV_MOD_APP_LIFECYCLE_SERVICE_ID,
        NV_MOD_APP_LIFECYCLE_EVENT_STATE_CHANGED,
        move |bytes| {
            if let Ok(ev) = decode_app_lifecycle_state_changed(bytes) {
                snapshot.set(Some(ev.snapshot));
            }
        },
    );

    on_cleanup(move || {
        if let Some(id) = guard_id.peek()
            && let Some(host) = try_use_direct_host()
            && let Some(client) = host.client::<DirectAppLifecycleClient>()
        {
            let _ = client.unregister_unload_guard(id);
        }
    });

    let toggle_guard = move |()| {
        let Some(host) = try_use_direct_host() else {
            status.set("Lifecycle host is unavailable here.".to_owned());
            return;
        };
        let Some(client) = host.client::<DirectAppLifecycleClient>() else {
            status.set("Lifecycle host is unavailable here.".to_owned());
            return;
        };
        if let Some(id) = guard_id.peek() {
            match client.unregister_unload_guard(id) {
                Ok(_) => {
                    guard_id.set(None);
                    snapshot.set(client.state().ok());
                    status.set(
                        "Draft saved — unload guard released (back/forward cache eligible)."
                            .to_owned(),
                    );
                }
                Err(err) => status.set(format!(
                    "Could not release guard: {}.",
                    describe_lifecycle_error(err)
                )),
            }
        } else {
            match client.register_unload_guard("Unsaved release notes") {
                Ok(id) => {
                    guard_id.set(Some(id));
                    snapshot.set(client.state().ok());
                    status.set(format!("Unload guard #{id} active — leaving tab warns the user."));
                }
                Err(err) => status.set(format!(
                    "Could not arm guard: {}.",
                    describe_lifecycle_error(err)
                )),
            }
        }
    };

    let refresh = move |()| match read_snapshot() {
        Some(snap) => {
            snapshot.set(Some(snap));
            status.set("Refreshed lifecycle snapshot from host.".to_owned());
        }
        None => {
            snapshot.set(None);
            status.set("Lifecycle host is unavailable here.".to_owned());
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "lifecycle-card",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .gap(6.0)
                        .padding(14.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, if guard_id.get().is_some() { t.status.accent.border } else { t.border.default })
                },
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0)) {
                    Text(
                        move || match snapshot.get() {
                            Some(s) => format!(
                                "{} · {}",
                                match s.state {
                                    AppState::Active => "Active",
                                    AppState::Inactive => "Inactive",
                                    AppState::Background => "Background",
                                    AppState::Suspended => "Suspended",
                                    AppState::Detached => "Detached",
                                },
                                match s.visibility {
                                    VisibilityState::Visible => "Visible",
                                    VisibilityState::Hidden => "Hidden",
                                }
                            ),
                            None => "Monitoring page lifecycle".to_owned(),
                        },
                        test_id: "lifecycle-state",
                        style: move || {
                            TypedStyle::new()
                                .min_width_px(0.0)
                                .flex_shrink(1.0)
                                .font_size(14.0)
                                .font_weight(600)
                                .color(use_theme().text.primary)
                        },
                    )
                    Text(
                        move || {
                            let count = snapshot.get().map_or(0, |s| s.active_guard_count);
                            format!("{count} guard{}", if count == 1 { "" } else { "s" })
                        },
                        test_id: "lifecycle-guard-count",
                        style: move || {
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .white_space(WhiteSpace::NoWrap)
                                .font_size(12.0)
                                .tabular_nums()
                                .color(use_theme().status.accent.text)
                        },
                    )
                }
                Text(
                    move || status.get(),
                    test_id: "lifecycle-status",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || TypedStyle::new().font_size(12.5).color(use_theme().text.secondary),
                )
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: move || if guard_id.get().is_some() { "Mark saved (release guard)" } else { "Mark unsaved (arm guard)" },
                    test_id: "lifecycle-toggle-guard",
                    size: ButtonSize::Sm,
                    variant: move || if guard_id.get().is_some() { ButtonVariant::Secondary } else { ButtonVariant::Primary },
                    on_press: toggle_guard,
                )
                Button(
                    label: "Refresh state",
                    test_id: "lifecycle-refresh",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: refresh,
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("app_lifecycle.rs"), "demo")
}

#[component]
pub fn ModuleAppLifecycleDemo() -> impl View {
    DemoPanel::new("pg-mod-app-lifecycle-root")
        .demo(UnsavedDraftGuard::new())
        .build()
}
