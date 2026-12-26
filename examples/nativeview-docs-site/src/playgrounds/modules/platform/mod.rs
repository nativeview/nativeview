//! Playgrounds of the modules between an app and its platform (`document-extract`, `storage`,
//! `system-env`, `web-html`), in the `pg_platform` chunk.

mod document_extract;
mod storage;
mod system_env;
mod web_html;

use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const DOCUMENT_EXTRACT: u8 = 0;
const STORAGE: u8 = 1;
const SYSTEM_ENV: u8 = 2;
const WEB_HTML: u8 = 3;

define_split_view!(
    pg_platform_split,
    "pg_platform",
    |kind: u8| match kind {
        DOCUMENT_EXTRACT => AnyView::new(document_extract::ModuleDocumentExtractDemo::new()),
        STORAGE => AnyView::new(storage::ModuleStorageDemo::new()),
        SYSTEM_ENV => AnyView::new(system_env::ModuleSystemEnvDemo::new()),
        WEB_HTML => AnyView::new(web_html::ModuleWebHtmlDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_platform", |reg| {
            nativeview_checkbox_web::register(reg);
        });
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-document-extract", "Document Extract", document_extract::source())
            .with_description("Search a PDF, a Word file, and a web page at once, for example for rent, budget, or flour.")
            .with_default_height(300),
        || pg_platform_split(DOCUMENT_EXTRACT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-storage", "Storage", storage::source())
            .with_description("Tick what is in the suitcase, then reload the page: the list is still there.")
            .with_default_height(300),
        || pg_platform_split(STORAGE),
    );
    reg.register_split(
        PlaygroundMeta::new("module-system-env", "System Environment", system_env::source())
            .with_description("One invitation, shown for the settings of your device and of two others.")
            .with_default_height(380),
        || pg_platform_split(SYSTEM_ENV),
    );
    reg.register_split(
        PlaygroundMeta::new("module-web-html", "Web HTML", web_html::source())
            .with_description("Open the answers. The browser folds them itself, and its page search finds them while closed.")
            .with_default_height(280),
        || pg_platform_split(WEB_HTML),
    );
}
