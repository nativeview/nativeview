//! Document chrome helpers for hydrated browser docs: persisted [`ThemeMode`], `<html data-theme*>`,
//! SSR override cleanup, document title, and custom-page scroll reset.

use nativeview_backend_web::wasm::document;
use nativeview_docs::{DocsLanguage, DocsViewport};
use nativeview_ui::{ColorHex, Theme, ThemeMode};
use wasm_bindgen::prelude::JsValue;

use crate::{LANGUAGE_STORAGE_KEY, THEME_MODE_STORAGE_KEY};
use crate::site::{custom_route_meta, nv_docs_site_config};
use crate::host::{APPEARANCE_STYLE_ATTR, DocsHost, appearance_token};

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// The user's persisted mode ([`ThemeMode::System`] when unset or unreadable).
pub(super) fn stored_theme_mode() -> ThemeMode {
    local_storage()
        .and_then(|s| s.get_item(THEME_MODE_STORAGE_KEY).ok().flatten())
        .and_then(|v| ThemeMode::parse(&v))
        .unwrap_or_default()
}

/// The reader's persisted SDK language ([`DocsLanguage::Rust`] when unset or unreadable).
pub(super) fn stored_language() -> DocsLanguage {
    local_storage()
        .and_then(|s| s.get_item(LANGUAGE_STORAGE_KEY).ok().flatten())
        .and_then(|v| DocsLanguage::parse(&v))
        .unwrap_or_default()
}

pub(super) fn persist_language(language: DocsLanguage) {
    if let Some(storage) = local_storage() {
        let _ = storage.set_item(LANGUAGE_STORAGE_KEY, language.as_str());
    }
}

pub(super) fn persist_theme_mode(mode: ThemeMode) {
    if let Some(storage) = local_storage() {
        let _ = match mode {
            ThemeMode::System => storage.remove_item(THEME_MODE_STORAGE_KEY),
            pinned => storage.set_item(THEME_MODE_STORAGE_KEY, pinned.as_str()),
        };
    }
}

/// Mirrors the mounted theme onto the document: `<html data-theme-mode>` (absent for System),
/// `<html data-nv-appearance>` (the authoritative attribute for themed chrome rules after
/// hydration), `<html data-theme>`, and the body colors.
pub(super) fn sync_document_theme(mode: ThemeMode, theme: &Theme) {
    let Some(doc) = document() else { return };
    let color_scheme = if theme.is_dark() {
        nativeview_system_env::ColorScheme::Dark
    } else {
        nativeview_system_env::ColorScheme::Light
    };
    let contrast = if matches!(
        theme.polarity,
        nativeview_ui::Polarity::HighContrastDark | nativeview_ui::Polarity::HighContrastLight
    ) {
        nativeview_system_env::ContrastLevel::High
    } else {
        nativeview_system_env::ContrastLevel::Standard
    };
    let appearance = nativeview_ui::Appearance {
        scheme: color_scheme,
        contrast,
    };
    if let Some(root) = doc.document_element() {
        let _ = match mode {
            ThemeMode::System => root.remove_attribute("data-theme-mode"),
            pinned => root.set_attribute("data-theme-mode", pinned.as_str()),
        };
        let _ = root.set_attribute("data-theme", if theme.is_dark() { "dark" } else { "light" });
        let _ = root.set_attribute(
            "data-nv-appearance",
            appearance_token(appearance),
        );
    }
    if let Some(body) = doc.body() {
        let style = format!(
            "margin:0;background-color:{};color:{};",
            theme.surface.canvas.hex(),
            theme.text.primary.hex()
        );
        let _ = body.set_attribute("style", &style);
    }
    let snap = nativeview_system_env::ThemeSnapshot {
        color_scheme: Some(color_scheme),
        contrast,
        ..nativeview_system_env::ThemeSnapshot::default()
    };
    let wire = snap.to_repr_c_bytes();
    nativeview_backend_web::document_host::publish_channel(&doc, nativeview_interop::CHANNEL_ID_THEME, &wire);
}

/// Drops the SSR node overrides once the client paints every node itself.
pub(super) fn remove_ssr_appearance_overrides() {
    if let Some(Ok(Some(style))) =
        document().map(|d| d.query_selector(&format!("style[{APPEARANCE_STYLE_ATTR}]")))
    {
        style.remove();
    }
}

pub(super) fn sync_document_title(route: &str, base_path: &str, host: &DocsHost) {
    let cfg = nv_docs_site_config(base_path);
    let title = if let Some(meta) = custom_route_meta(route) {
        meta.title.to_owned()
    } else if let Some(cr) = cfg.content_route_for(route) {
        let page_title = host
            .state_handle()
            .read_with(|s| s.site.page(&cr).map(|p| p.title.clone()))
            .flatten();
        if let Some(pt) = page_title {
            format!("{pt} — {}", cfg.site_title)
        } else if nativeview_docs::is_api_content_route(&cr) {
            format!("API Reference — {}", cfg.site_title)
        } else {
            cfg.site_title
        }
    } else {
        cfg.site_title
    };
    if let Some(doc) = document() {
        doc.set_title(&title);
    }
}

pub(super) fn install_panic_hook() {
    use std::sync::Once;
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            web_sys::console::error_1(&JsValue::from_str(&format!(
                "[nativeview-docs-site panic] {info}"
            )));
        }));
    });
}

pub(super) fn device_pixel_ratio() -> f32 {
    web_sys::window()
        .map(|w| w.device_pixel_ratio() as f32)
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(1.0)
}

pub(super) fn measure_browser_viewport(
    window: &web_sys::Window,
    container: &web_sys::Element,
) -> DocsViewport {
    let win_w = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1280.0);
    let win_h = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(800.0);
    let rect = container.get_bounding_client_rect();
    let w = if rect.width().is_finite() && rect.width() > 0.0 {
        rect.width().min(win_w) as f32
    } else {
        win_w as f32
    };
    let h = if rect.height().is_finite() && rect.height() > 0.0 {
        rect.height().max(win_h) as f32
    } else {
        win_h as f32
    };
    DocsViewport::new(w, h)
}
