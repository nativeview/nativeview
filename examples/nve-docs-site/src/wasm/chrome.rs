//! Document chrome helpers for hydrated browser docs: persisted [`ThemeMode`], `<html data-theme*>`,
//! SSR override cleanup, document title, scroll container reset, and timed `"✓ Copied"` auto-reset.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use nve_ui::{ColorHex, Theme, ThemeMode};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::THEME_MODE_STORAGE_KEY;
use crate::host::DocsHost;
use crate::site::{embedded_compiled_site, nve_docs_site_config};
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

/// Mirrors the mounted theme onto the document: `<html data-theme-mode>` (absent for System, the
/// attribute the SSR chrome rules key on), `<html data-theme>`, and the body colors.
pub(super) fn sync_document_theme(mode: ThemeMode, theme: &Theme) {
    let Some(doc) = document() else { return };
    if let Some(root) = doc.document_element() {
        let _ = match mode {
            ThemeMode::System => root.remove_attribute("data-theme-mode"),
            pinned => root.set_attribute("data-theme-mode", pinned.as_str()),
        };
        let _ = root.set_attribute("data-theme", if theme.is_dark() { "dark" } else { "light" });
    }
    if let Some(body) = doc.body() {
        let style = format!(
            "margin:0;background-color:{};color:{};",
            theme.surface.canvas.hex(),
            theme.text.primary.hex()
        );
        let _ = body.set_attribute("style", &style);
    }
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
    let cfg = nve_docs_site_config(base_path);
    let title = match route {
        "/" => format!("{} — Native-speed UI in Rust", cfg.site_title),
        "/examples" => format!("Examples & Live Playgrounds — {}", cfg.site_title),
        other => match cfg.content_route_for(other).and_then(|cr| site.page(&cr)) {
            Some(page) => format!("{} — {}", page.title, cfg.site_title),
            None => cfg.site_title,
        },
    };
    if let Some(doc) = document() {
        doc.set_title(&title);
    }
}

/// Schedules a 2-second auto-reset of the active `"✓ Copied"` button state keyed by `seq`
/// (so rapid re-copies never reset prematurely).
pub(super) fn schedule_copy_reset(
    session: Weak<RefCell<DocsWebSession>>,
    host: Rc<DocsHost>,
    seq: u64,
) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let cb = Closure::once_into_js(move || {
        if host.state_handle().clear_copied_code_if_seq(seq) {
            schedule_session_repaint(session);
        }
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
        cb.unchecked_ref(),
        COPY_FEEDBACK_RESET_MS,
    );
}
