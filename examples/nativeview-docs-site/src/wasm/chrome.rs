//! Document chrome helpers for hydrated browser docs: persisted [`ThemeMode`], `<html data-theme*>`,
//! SSR override cleanup, document title, scroll container reset, and timed `"✓ Copied"` auto-reset.

use std::cell::RefCell;
use std::rc::Weak;

use nativeview_docs::DocsViewport;
use nativeview_ui::{ColorHex, Theme, ThemeMode};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::JsValue;

use crate::THEME_MODE_STORAGE_KEY;
use crate::host::DocsHost;
use crate::site::{custom_route_meta, embedded_compiled_site, nv_docs_site_config};
use crate::ssr::APPEARANCE_STYLE_ATTR;

use super::{DocsWebSession, schedule_session_repaint};

const COPY_FEEDBACK_RESET_MS: i32 = 2000;

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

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
            crate::ssr::appearance_token(appearance),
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

pub(super) fn reset_scroll_containers() {
    if let Some(doc) = document() {
        for sel in [
            "[data-testid=\"docs-custom-scroll\"]",
            "[data-testid=\"docs-main-scroll\"]",
        ] {
            if let Ok(Some(el)) = doc.query_selector(sel) {
                el.set_scroll_top(0);
            }
        }
    }
}

pub(super) fn sync_document_title(route: &str, base_path: &str) {
    let site = embedded_compiled_site();
    let cfg = nv_docs_site_config(base_path);
    let title = if let Some(meta) = custom_route_meta(route) {
        meta.title.to_owned()
    } else {
        match cfg.content_route_for(route).and_then(|cr| site.page(&cr)) {
            Some(page) => format!("{} — {}", page.title, cfg.site_title),
            None => cfg.site_title,
        }
    };
    if let Some(doc) = document() {
        doc.set_title(&title);
    }
}

/// Cancels any previously scheduled copy-feedback reset timer.
pub(super) fn cancel_copy_reset(timer: &mut Option<i32>) {
    if let Some(handle) = timer.take()
        && let Some(window) = web_sys::window()
    {
        window.clear_timeout_with_handle(handle);
    }
}

/// Schedules a 2-second auto-reset of the active `"✓ Copied"` button state keyed by `seq`,
/// capturing `Weak<DocsHost>` and returning the timeout handle so rapid re-copies or session
/// teardown cancel stale timers cleanly.
pub(super) fn schedule_copy_reset(
    session: Weak<RefCell<DocsWebSession>>,
    host: Weak<DocsHost>,
    seq: u64,
) -> Option<i32> {
    let window = web_sys::window()?;
    let cb = Closure::once_into_js(move || {
        if let Some(strong_session) = session.upgrade()
            && let Ok(mut guard) = strong_session.try_borrow_mut()
        {
            guard.copy_reset_timer = None;
        }
        if let Some(strong_host) = host.upgrade()
            && strong_host.state_handle().clear_copied_code_if_seq(seq)
        {
            schedule_session_repaint(session);
        }
    });
    window
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.unchecked_ref(),
            COPY_FEEDBACK_RESET_MS,
        )
        .ok()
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
