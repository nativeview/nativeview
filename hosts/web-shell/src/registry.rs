//! App-agnostic web shell application registry ([`WebAppDescriptor`]).

use std::fmt::Write as _;
use std::sync::{OnceLock, RwLock};

use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_engine::Viewport;

#[cfg(target_arch = "wasm32")]
pub trait WebTvExtension {
    fn set_enabled(&self, enabled: bool) -> bool;
    fn is_enabled(&self) -> bool;
    fn platform_name(&self) -> String;
    fn last_action(&self) -> String;
    fn action_log(&self) -> String;
    fn clear_action_log(&self);
    fn controller_released(&self) -> bool;
    fn teardown(&self);
}

#[cfg(target_arch = "wasm32")]
pub type AttachTvExtensionFn = fn(
    &web_sys::Window,
    &web_sys::Element,
    &std::rc::Rc<std::cell::RefCell<WebAppSession>>,
    Option<nativeview_backend_web_runtime::SnapshotTrigger>,
) -> Box<dyn WebTvExtension>;

/// Called with the mount element once the app runs live in a browser (never for SSR or
/// prerendering), e.g. to play its motion values under that element.
#[cfg(target_arch = "wasm32")]
pub type LiveMountFn = fn(&web_sys::Element);

pub type SessionWithStateBuilderFn = fn(SurfaceId, WebBackend, Viewport, Option<&[u8]>) -> (WebAppSession, bool);

/// Declarative registration entry for one web-hosted NativeView application.
#[derive(Clone, Copy)]
pub struct WebAppDescriptor {
    pub slug: &'static str,
    pub app_name: &'static str,
    pub label: &'static str,
    pub title: &'static str,
    pub brand_title: &'static str,
    pub schema_version: u32,
    pub supports_tv_mode: bool,
    pub build_session_with_state: SessionWithStateBuilderFn,
    #[cfg(target_arch = "wasm32")]
    pub attach_tv: Option<AttachTvExtensionFn>,
    #[cfg(target_arch = "wasm32")]
    pub on_live_mount: Option<LiveMountFn>,
}

impl WebAppDescriptor {
    pub fn build_session(&self, sid: SurfaceId, backend: WebBackend, vp: Viewport) -> WebAppSession {
        (self.build_session_with_state)(sid, backend, vp, None).0
    }
}

static APP_REGISTRY: OnceLock<RwLock<Vec<WebAppDescriptor>>> = OnceLock::new();

fn registry() -> &'static RwLock<Vec<WebAppDescriptor>> {
    APP_REGISTRY.get_or_init(|| RwLock::new(crate::apps::builtin_descriptors()))
}

pub fn register_web_app(desc: WebAppDescriptor) {
    let mut guard = registry().write().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = guard.iter_mut().find(|d| d.slug == desc.slug) { *slot = desc; } else { guard.push(desc); }
}

pub fn registered_apps() -> Vec<WebAppDescriptor> {
    registry().read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn find_app(slug: &str) -> Option<WebAppDescriptor> {
    let key = slug.trim();
    registry().read().unwrap_or_else(|e| e.into_inner()).iter().find(|d| d.slug.eq_ignore_ascii_case(key)).copied()
}

pub fn schema_version_for_slug(slug: &str) -> Option<u32> { find_app(slug).map(|d| d.schema_version) }

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""), '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"), '\r' => out.push_str("\\r"), '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => { let _ = write!(out, "\\u{:04x}", c as u32); }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Serializes registered app descriptors as a compact JSON array (zero `serde_json` dep).
pub fn registered_apps_json() -> String {
    let mut out = String::from("[");
    for (idx, a) in registered_apps().iter().enumerate() {
        if idx > 0 { out.push(','); }
        out.push_str("{\"slug\":"); push_json_str(&mut out, a.slug);
        out.push_str(",\"appName\":"); push_json_str(&mut out, a.app_name);
        out.push_str(",\"label\":"); push_json_str(&mut out, a.label);
        out.push_str(",\"title\":"); push_json_str(&mut out, a.title);
        out.push_str(",\"brandTitle\":"); push_json_str(&mut out, a.brand_title);
        let _ = write!(out, ",\"schemaVersion\":{},\"supportsTvMode\":{}}}", a.schema_version, a.supports_tv_mode);
    }
    out.push(']'); out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WebAppSessionExt;
    use nativeview_view::{Node, Text};

    fn build_custom_with_state(sid: SurfaceId, backend: WebBackend, vp: Viewport, _: Option<&[u8]>) -> (WebAppSession, bool) {
        (WebAppSession::new_reactive_view(sid, || Node::new().test_id("custom-root").child(Text("Custom App")), |_| {}, backend, vp), false)
    }

    #[test]
    fn custom_app_registers_looks_up_and_renders_without_demo_features() {
        register_web_app(WebAppDescriptor {
            slug: "custom-unit-test", app_name: "CustomUnitTestApp", label: "Custom",
            title: "Custom App", brand_title: "Custom Brand", schema_version: 7, supports_tv_mode: false,
            build_session_with_state: build_custom_with_state,
            #[cfg(target_arch = "wasm32")] attach_tv: None,
            #[cfg(target_arch = "wasm32")] on_live_mount: None,
        });
        let found = find_app("CUSTOM-UNIT-TEST").expect("case-insensitive lookup");
        assert_eq!(found.app_name, "CustomUnitTestApp");
        assert_eq!(schema_version_for_slug("custom-unit-test"), Some(7));
        assert!(registered_apps_json().contains("\"slug\":\"custom-unit-test\""));

        let mut session = found.build_session(SurfaceId::ROOT, WebBackend::new(), Viewport { width: 640.0, height: 480.0, scale_factor: 1.0 });
        session.render_initial().expect("render custom registered app");
        assert!(session.store().live_nodes().any(|id| {
            session
                .store()
                .try_row::<nativeview_tables::tables::TextContent>(id)
                .is_some_and(|t| t.text().contains("Custom App"))
        }));
        #[cfg(feature = "ssr")]
        assert!(session.render_html().contains("Custom App"));
    }
}
