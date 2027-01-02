//! Playgrounds of the modules between an app and its platform (`assets`, `document-extract`,
//! `http`, `native-component`, `secure-store`, `storage`, `system-env`, `updater`, `web-element`,
//! `web-html`, `websocket`, `webview`, `widgets`), in the `pg_platform` chunk.

mod assets;
mod document_extract;
mod http;
mod native_component;
mod secure_store;
mod socket;
mod storage;
mod system_env;
mod updater;
mod web_element;
mod web_html;
mod webview;
mod widgets;

use crate::playgrounds::source::demo_source;
#[cfg(feature = "web")]
pub(crate) use native_component::{RATING_CARD_NAME, RATING_CARD_TAG};

use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const DOCUMENT_EXTRACT: u8 = 0;
const STORAGE: u8 = 1;
const SYSTEM_ENV: u8 = 2;
const WEB_HTML: u8 = 3;
const WEBVIEW: u8 = 4;
const WEBSOCKET: u8 = 5;
const WEB_ELEMENT: u8 = 6;
const ASSETS: u8 = 7;
const HTTP: u8 = 8;
const NATIVE_COMPONENT: u8 = 9;
const WIDGETS: u8 = 10;
const UPDATER: u8 = 11;
const SECURE_STORE: u8 = 12;

define_split_view!(
    pg_platform_split,
    "pg_platform",
    |kind: u8| match kind {
        DOCUMENT_EXTRACT => AnyView::new(document_extract::ModuleDocumentExtractDemo::new()),
        STORAGE => AnyView::new(storage::ModuleStorageDemo::new()),
        SYSTEM_ENV => AnyView::new(system_env::ModuleSystemEnvDemo::new()),
        WEB_HTML => AnyView::new(web_html::ModuleWebHtmlDemo::new()),
        WEBSOCKET => AnyView::new(socket::ModuleSocketDemo::new()),
        WEBVIEW => AnyView::new(webview::ModuleWebviewDemo::new()),
        WEB_ELEMENT => AnyView::new(web_element::ModuleWebElementDemo::new()),
        ASSETS => AnyView::new(assets::ModuleAssetsDemo::new()),
        HTTP => AnyView::new(http::ModuleHttpDemo::new()),
        NATIVE_COMPONENT => AnyView::new(native_component::ModuleNativeComponentDemo::new()),
        WIDGETS => AnyView::new(widgets::ModuleWidgetsDemo::new()),
        UPDATER => AnyView::new(updater::ModuleUpdaterDemo::new()),
        SECURE_STORE => AnyView::new(secure_store::ModuleSecureStoreDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_platform", |reg| {
            nativeview_checkbox_web::register(reg);
            nativeview_webview_web::register_webview_web_tables(reg);
            nativeview_native_component_web::register(
                reg,
                nativeview_native_component_web::NativeComponentWebSystem::new()
                    .with_element(RATING_CARD_NAME, RATING_CARD_TAG),
            );
            nativeview_widgets_web::WidgetWebSystem::register_in(reg);
            reg.register(nativeview_web_element_web::WebElementWebSystem);
        });
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            static ON: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            crate::playgrounds::provide_host_service(&ON, |state| {
                let webview = nativeview_webview_web::web_web_view();
                state.register_op(Box::new(nativeview_webview_web::web_web_view_host_ops(std::sync::Arc::clone(&webview))));
                if let Ok(events) =
                    nativeview_webview_web::subscribe_web_web_view(&webview, state.event_sink(), state.surface())
                {
                    state.retain_guard(Box::new(events));
                }
            });
        }
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-document-extract", "Document Extract", demo_source(document_extract::FILE))
            .with_description("Search a PDF, a Word file, and a web page at once, for example for rent, budget, or flour.")
            .with_default_height(300),
        || pg_platform_split(DOCUMENT_EXTRACT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-storage", "Storage", demo_source(storage::FILE))
            .with_description("Tick what is in the suitcase, then reload the page: the list is still there.")
            .with_default_height(300),
        || pg_platform_split(STORAGE),
    );
    reg.register_split(
        PlaygroundMeta::new("module-system-env", "System Environment", demo_source(system_env::FILE))
            .with_description("One invitation, shown for the settings of your device and of two others.")
            .with_default_height(380),
        || pg_platform_split(SYSTEM_ENV),
    );
    reg.register_split(
        PlaygroundMeta::new("module-web-html", "Web HTML", demo_source(web_html::FILE))
            .with_description("Open the answers. The browser folds them itself, and its page search finds them while closed.")
            .with_default_height(280),
        || pg_platform_split(WEB_HTML),
    );
    reg.register_split(
        PlaygroundMeta::new("module-websocket", "WebSocket", demo_source(socket::FILE))
            .with_description("Step through the delay before each attempt to reconnect.")
            .with_default_height(260),
        || pg_platform_split(WEBSOCKET),
    );
    reg.register_split(
        PlaygroundMeta::new("module-webview", "WebView", demo_source(webview::FILE))
            .with_description("Choose a pickup point on the embedded web page: it tells the app, which takes the order.")
            .with_default_height(340),
        || pg_platform_split(WEBVIEW),
    );
    reg.register_split(
        PlaygroundMeta::new("module-web-element", "Web Element", demo_source(web_element::FILE))
            .with_description("Drive a Shadow DOM custom element with reactive attributes and classes while keeping its own upgraded class.")
            .with_default_height(260),
        || pg_platform_split(WEB_ELEMENT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-assets", "Assets", demo_source(assets::FILE))
            .with_description("Resolve bundled asset:// URIs, inspect space encoding, and see path traversal blocked before any network request.")
            .with_default_height(320),
        || pg_platform_split(ASSETS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-http", "HTTP", demo_source(http::FILE))
            .with_description("Send real browser GET, HEAD, byte-capped, and 404 requests against the docs origin.")
            .with_default_height(300),
        || pg_platform_split(HTTP),
    );
    reg.register_split(
        PlaygroundMeta::new("module-native-component", "Native Component", demo_source(native_component::FILE))
            .with_description("Mount a host-registered Custom Element with binary NvBinValue props and bubbling events, or switch to an unregistered name to inspect the fallback.")
            .with_default_height(240),
        || pg_platform_split(NATIVE_COMPONENT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-widgets", "Widgets", demo_source(widgets::FILE))
            .with_description("Interact with a WidgetDomain hydration card across Home Screen and Lock Screen sizes with privacy redaction and tinted accents.")
            .with_default_height(310),
        || pg_platform_split(WIDGETS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-updater", "Updater", demo_source(updater::FILE))
            .with_description("Simulate deterministic phased rollout percentages, SemVer upgrade checks, SHA-256 digests, and HTTPS feed enforcement.")
            .with_default_height(310),
        || pg_platform_split(UPDATER),
    );
    reg.register_split(
        PlaygroundMeta::new("module-secure-store", "Secure Store", demo_source(secure_store::FILE))
            .with_description("Store, rotate, reveal, and delete (service, account) secrets with key validation in an in-memory browser vault preview.")
            .with_default_height(250),
        || pg_platform_split(SECURE_STORE),
    );
}
