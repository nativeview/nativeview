//! Reader-initiated checks. None of these actions requests a credential or captures media.
use crate::playgrounds::source::region;
use nativeview_docs::DemoPanel;
use nativeview_reactive::{SharedSignal, use_shared_signal};
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, use_theme};
use nativeview_view::{AnyView, view};

type Message = SharedSignal<&'static str>;

fn check_card(
    id: &'static str,
    title: &'static str,
    hint: &'static str,
    label: &'static str,
    action: impl Fn(Message) + 'static,
) -> AnyView {
    let message = Message::new(hint);
    let status = use_shared_signal(&message);
    let press = move |()| action(message.clone());
    let card = view! {
        Node(style: move || TypedStyle::col().width_px(320.0).max_width_pct(100.0)
            .gap(14.0).padding(18.0).radius(16.0).border(1.0, use_theme().border.default)
            .background(use_theme().surface.subtle)) {
            Text(title, style: move || TypedStyle::new().font_size(19.0).font_weight(600).color(use_theme().text.primary))
            Text(move || status.get(), style: move || TypedStyle::new().font_size(15.0).color(use_theme().text.secondary))
            Button(label: label, test_id: id, on_press: press)
        }
    };
    AnyView::new(
        DemoPanel::new(format!("pg-mod-{id}-root"))
            .demo(card)
            .build(),
    )
}

// region: network
pub(super) fn network() -> AnyView {
    use nativeview_network::DirectNetworkClient;
    let host = nativeview_app::use_direct_host();
    check_card(
        "network",
        "Offline maps",
        "Check your connection before downloading the city map.",
        "Check connection",
        move |message| {
            let path = host
                .client::<DirectNetworkClient>()
                .and_then(|client| client.status().ok());
            message.set(match path {
                None => "Connection details are unavailable here.",
                Some(s) if !s.online => "You’re offline. Try again when you reconnect.",
                Some(s) if s.constrained || s.expensive || s.metered => {
                    "Wait for Wi-Fi to save mobile data."
                }
                Some(_) => "You’re online. Check your data plan before downloading.",
            });
        },
    )
}
// endregion: network

// region: permissions
pub(super) fn permissions() -> AnyView {
    use nativeview_permissions::{DirectPermissionsClient, Permission, PermissionState};
    let host = nativeview_app::use_direct_host();
    check_card(
        "permissions",
        "Video call",
        "Check camera access before you join. The camera stays off.",
        "Check camera access",
        move |message| {
            let Some(client) = host.client::<DirectPermissionsClient>() else {
                message.set("Camera checks are unavailable here.");
                return;
            };
            client.check(
                Permission::Camera,
                Box::new(move |result| {
                    message.set(match result {
                        Ok(PermissionState::Granted) => "Camera access is allowed.",
                        Ok(PermissionState::NotDetermined) => {
                            "You may be asked for access when you turn on video."
                        }
                        Ok(PermissionState::Denied | PermissionState::PermanentlyDenied) => {
                            "Allow camera access in your settings to join with video."
                        }
                        Ok(PermissionState::Restricted) => "Your device restricts camera access.",
                        _ => "Camera checks are unavailable here.",
                    });
                }),
            );
        },
    )
}
// endregion: permissions

// region: biometrics
pub(super) fn biometrics() -> AnyView {
    use nativeview_biometrics::DirectBiometricsClient;
    let host = nativeview_app::use_direct_host();
    check_card(
        "biometrics",
        "Passkey sign-in",
        "Find out if your browser can suggest passkeys in a sign-in field.",
        "Check autofill",
        move |message| {
            let Some(client) = host.client::<DirectBiometricsClient>() else {
                message.set("Passkey checks are unavailable here.");
                return;
            };
            client.is_conditional_mediation_available(Box::new(move |result| {
                message.set(match result {
                    Ok(true) => "Your browser can suggest passkeys in the username field.",
                    Ok(false) => "Use a separate sign-in button on this device.",
                    Err(_) => "Passkey checks are unavailable here.",
                });
            }));
        },
    )
}
// endregion: biometrics

pub(super) fn source(key: &str) -> &'static str {
    region(include_str!("access.rs"), key)
}
