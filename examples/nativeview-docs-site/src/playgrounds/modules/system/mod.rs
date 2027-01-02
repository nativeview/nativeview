//! Playgrounds of the modules that reach out of the page into the system (`app-scene`,
//! `desktop-menu`, `filesystem`, `haptics`, `linking`, `media-picker`, `notifications`, `share`,
//! `splash`, `web-auth`), in the `pg_system` chunk.

mod access;
mod app_scene;
mod desktop_menu;
mod filesystem;
mod haptics;
mod linking;
mod media_picker;
mod notifications;
mod share;
mod splash;
mod web_auth;

use crate::playgrounds::source::demo_source;
use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const FILESYSTEM: u8 = 0;
const LINKING: u8 = 1;
const MEDIA_PICKER: u8 = 2;
const SHARE: u8 = 3;
const HAPTICS: u8 = 4;
const NOTIFICATIONS: u8 = 5;

const BIOMETRICS: u8 = 6;
const NETWORK: u8 = 7;
const PERMISSIONS: u8 = 8;
const SPLASH: u8 = 9;
const WEB_AUTH: u8 = 10;
const APP_SCENE: u8 = 11;
const DESKTOP_MENU: u8 = 12;
define_split_view!(
    pg_system_split,
    "pg_system",
    |kind: u8| match kind {
        FILESYSTEM => AnyView::new(filesystem::ModuleFilesystemDemo::new()),
        LINKING => AnyView::new(linking::ModuleLinkingDemo::new()),
        MEDIA_PICKER => AnyView::new(media_picker::ModuleMediaPickerDemo::new()),
        SHARE => AnyView::new(share::ModuleShareDemo::new()),
        HAPTICS => AnyView::new(haptics::ModuleHapticsDemo::new()),
        BIOMETRICS => access::biometrics(),
        NETWORK => access::network(),
        PERMISSIONS => access::permissions(),
        SPLASH => AnyView::new(splash::ModuleSplashDemo::new()),
        WEB_AUTH => AnyView::new(web_auth::ModuleWebAuthDemo::new()),
        APP_SCENE => AnyView::new(app_scene::ModuleAppSceneDemo::new()),
        DESKTOP_MENU => AnyView::new(desktop_menu::ModuleDesktopMenuDemo::new()),
        NOTIFICATIONS => {
            #[cfg(all(target_arch = "wasm32", feature = "web"))]
            {
                let path = nativeview_docs::try_use_docs_state()
                    .map(|docs| {
                        docs.with_untracked(|state| {
                            state.config.resolve_asset_href(
                                nativeview_notifications_web::DEFAULT_SERVICE_WORKER_PATH,
                            )
                        })
                    })
                    .unwrap_or_else(|| {
                        nativeview_notifications_web::DEFAULT_SERVICE_WORKER_PATH.to_owned()
                    });
                nativeview_notifications_web::register_notifications_service_worker(&path);
            }
            AnyView::new(notifications::ModuleNotificationsDemo::new())
        }
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            use nativeview_clipboard_web::{web_clipboard, web_clipboard_host_ops};
            use nativeview_filesystem_web::{web_filesystem, web_filesystem_host_ops};
            use nativeview_haptics_web::{HapticWebSystem, WebHaptics};
            use nativeview_media_picker_web::{web_media_picker, web_media_picker_host_ops};
            use nativeview_notifications_web::{web_notifications, web_notifications_host_ops};
            use nativeview_share_web::{web_share, web_share_host_ops};
            use nativeview_web_auth_web::{web_web_auth, web_web_auth_host_ops};

            static ON: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            crate::playgrounds::provide_host_service(&ON, |state| {
                state.register_op(Box::new(web_clipboard_host_ops(web_clipboard())));
                state.register_op(Box::new(web_filesystem_host_ops(web_filesystem())));
                state.register_op(Box::new(web_media_picker_host_ops(web_media_picker())));
                state.register_op(Box::new(web_share_host_ops(web_share())));
                state.register_op(Box::new(nativeview_biometrics::box_biometrics_host_ops(
                    std::sync::Arc::new(nativeview_biometrics_web::WebBiometrics::default()),
                )));
                state.register_op(Box::new(nativeview_network::box_network_host_ops(
                    std::sync::Arc::new(nativeview_network_web::WebNetwork::default()),
                )));
                state.register_op(Box::new(nativeview_permissions::box_permissions_host_ops(
                    std::sync::Arc::new(nativeview_permissions_web::WebPermissions::default()),
                )));
                state.register_op(Box::new(web_notifications_host_ops(web_notifications())));
                state.register_op(Box::new(web_web_auth_host_ops(web_web_auth())));
                state.register_op(Box::new(nativeview_haptics::box_haptics_host_ops(
                    std::sync::Arc::new(WebHaptics::default()),
                )));
            });
            nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_system", |reg| {
                reg.register(HapticWebSystem::new());
            });
        }
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-filesystem", "Filesystem", demo_source(filesystem::FILE))
            .with_description("Write a note and save it as a file, or open a text file from your device. The file stays on it.")
            .with_default_height(260),
        || pg_system_split(FILESYSTEM),
    );
    reg.register_split(
        PlaygroundMeta::new("module-linking", "Linking", demo_source(linking::FILE))
            .with_description("Each row opens the app that handles it: the browser, the phone, or the mail app.")
            .with_default_height(300),
        || pg_system_split(LINKING),
    );
    reg.register_split(
        PlaygroundMeta::new("module-media-picker", "Media Picker", demo_source(media_picker::FILE))
            .with_description("Add up to four photos of your device. They stay on it: the page only shows them.")
            .with_default_height(320),
        || pg_system_split(MEDIA_PICKER),
    );
    reg.register_split(
        PlaygroundMeta::new("module-share", "Share", demo_source(share::FILE))
            .with_description("Share the event with the share sheet of your system. Where there is none, the button copies the link.")
            .with_default_height(240),
        || pg_system_split(SHARE),
    );
    reg.register_split(
        PlaygroundMeta::new("module-haptics", "Haptics", demo_source(haptics::FILE))
            .with_description("Feel a tick on each step, a hard stop at the ends, and a confirmation pattern when booking. On iOS Safari each tap plays a single switch tick; most desktop browsers stay silent.")
            .with_default_height(220),
        || pg_system_split(HAPTICS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-notifications", "Notifications", demo_source(notifications::FILE))
            .with_description("Allow notifications, then switch to another window: the reminder arrives after 5 seconds.")
            .with_default_height(240),
        || pg_system_split(NOTIFICATIONS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-biometrics", "Biometrics", access::source("biometrics"))
            .with_default_height(260),
        || pg_system_split(BIOMETRICS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-network", "Network", access::source("network"))
            .with_default_height(260),
        || pg_system_split(NETWORK),
    );
    reg.register_split(
        PlaygroundMeta::new("module-permissions", "Permissions", access::source("permissions"))
            .with_default_height(260),
        || pg_system_split(PERMISSIONS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-splash", "Splash Screen", demo_source(splash::FILE))
            .with_description("Hold a launch screen across cold start, inspect icon metrics, and replay Fade, Scale + fade, or Instant handoffs.")
            .with_default_height(290),
        || pg_system_split(SPLASH),
    );
    reg.register_split(
        PlaygroundMeta::new("module-web-auth", "Web Auth", demo_source(web_auth::FILE))
            .with_description("Sign in through a real same-origin browser popup, validate authorization URLs before launch, and inspect the callback code and state.")
            .with_default_height(240),
        || pg_system_split(WEB_AUTH),
    );
    reg.register_split(
        PlaygroundMeta::new("module-app-scene", "App Scene", demo_source(app_scene::FILE))
            .with_description("Open singleton secondary windows and status flyouts to watch Adaptive Dock presence and app-wide progress indicators update.")
            .with_default_height(240),
        || pg_system_split(APP_SCENE),
    );
    reg.register_split(
        PlaygroundMeta::new("module-desktop-menu", "Desktop Menu", demo_source(desktop_menu::FILE))
            .with_description("Build a validated command menu tree, switch between macOS and Windows/Linux accelerator formatting, and patch live enabled state.")
            .with_default_height(240),
        || pg_system_split(DESKTOP_MENU),
    );
}
