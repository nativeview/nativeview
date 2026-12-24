//! Browser [`DeviceTier`] and [`MediaEnv`] probing from `document.__nvHost.deviceTier` and
//! `document.documentElement.dataset.nvTier` (`data-nv-tier`).

use nativeview_abi::DeviceTier;
#[cfg(target_arch = "wasm32")]
use nativeview_tables::media::MediaEnv;

/// DOM attribute on `<html>` corresponding to `document.documentElement.dataset.nvTier`.
#[cfg(target_arch = "wasm32")]
pub const DEVICE_TIER_ATTR: &str = "data-nv-tier";

/// Resolves the active [`DeviceTier`] from `document.__nvHost.deviceTier` (preferred) and
/// `document.documentElement.dataset.nvTier` (fallback), defaulting to [`DeviceTier::Standard`].
#[inline]
#[must_use]
pub fn parse_browser_device_tier(host_tier: Option<&str>, dataset_tier: Option<&str>) -> DeviceTier {
    host_tier
        .and_then(DeviceTier::parse)
        .or_else(|| dataset_tier.and_then(DeviceTier::parse))
        .unwrap_or(DeviceTier::Standard)
}

/// Reads the live browser [`DeviceTier`] from `document.__nvHost?.deviceTier` or
/// `document.documentElement?.getAttribute("data-nv-tier")` (`dataset.nvTier`), defaulting to
/// [`DeviceTier::Standard`].
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn browser_device_tier(document: &web_sys::Document) -> DeviceTier {
    let host_tier = js_sys::Reflect::get(document.as_ref(), &wasm_bindgen::JsValue::from_str("__nvHost"))
        .ok()
        .filter(|v| v.is_object())
        .and_then(|host| js_sys::Reflect::get(&host, &wasm_bindgen::JsValue::from_str("deviceTier")).ok())
        .and_then(|v| v.as_string());
    let dataset_tier = document
        .document_element()
        .and_then(|el| el.get_attribute(DEVICE_TIER_ATTR));
    parse_browser_device_tier(host_tier.as_deref(), dataset_tier.as_deref())
}

/// Constructs a live browser [`MediaEnv`] from `window` (viewport dimensions, color scheme,
/// reduced motion, coarse pointer, and [`DeviceTier`]).
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn browser_media_env(window: &web_sys::Window) -> MediaEnv {
    let width_pt = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(MediaEnv::default().width_pt, |v| v as f32);
    let height_pt = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(MediaEnv::default().height_pt, |v| v as f32);
    let matches = |q: &str| {
        window
            .match_media(q)
            .ok()
            .flatten()
            .is_some_and(|mql| mql.matches())
    };
    let device_tier = window
        .document()
        .map_or(DeviceTier::Standard, |doc| browser_device_tier(&doc));

    let contrast = if matches("(prefers-contrast: more)") {
        nativeview_tables::media::MediaContrastPref::More
    } else if matches("(prefers-contrast: less)") {
        nativeview_tables::media::MediaContrastPref::Less
    } else if matches("(prefers-contrast: custom)") {
        nativeview_tables::media::MediaContrastPref::Custom
    } else {
        nativeview_tables::media::MediaContrastPref::NoPreference
    };

    MediaEnv {
        width_pt,
        height_pt,
        dark_mode: matches("(prefers-color-scheme: dark)"),
        reduced_motion: matches("(prefers-reduced-motion: reduce)"),
        coarse_pointer: matches("(pointer: coarse)"),
        device_tier,
        is_print: matches("print"),
        contrast,
        forced_colors: matches("(forced-colors: active)"),
        ..MediaEnv::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::SurfaceId;
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::Viewport;
    use nativeview_interop::traits::use_trait;
    use nativeview_view::{Text, View};

    use crate::session::WebAppSession;

    #[test]
    fn parse_browser_device_tier_prefers_host_then_dataset_then_standard() {
        assert_eq!(parse_browser_device_tier(None, None), DeviceTier::Standard);
        assert_eq!(
            parse_browser_device_tier(Some("constrained"), Some("high")),
            DeviceTier::Constrained
        );
        assert_eq!(
            parse_browser_device_tier(Some("HIGH"), None),
            DeviceTier::High
        );
        assert_eq!(
            parse_browser_device_tier(None, Some("constrained")),
            DeviceTier::Constrained
        );
        assert_eq!(
            parse_browser_device_tier(Some("invalid"), Some("high")),
            DeviceTier::High
        );
        assert_eq!(
            parse_browser_device_tier(Some("invalid"), Some("unknown")),
            DeviceTier::Standard
        );
    }

    #[test]
    fn session_seed_and_set_device_tier_updates_reactive_trait() {
        fn app_view() -> impl View {
            Text(move || match use_trait::<DeviceTier>() {
                DeviceTier::Constrained => "tier-constrained",
                DeviceTier::Standard => "tier-standard",
                DeviceTier::High => "tier-high",
            })
        }

        let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, app_view);
        let mut session = WebAppSession::new_reactive(
            SurfaceId::ROOT,
            app,
            |_| {},
            WebBackend::new(),
            Viewport::default(),
        );

        assert!(session.seed_device_tier(DeviceTier::Constrained));
        session.render_and_submit().expect("frame 1");
        assert!(
            session.render_html().contains("tier-constrained"),
            "expected seeded constrained tier in Frame 1 HTML: {}",
            session.render_html()
        );

        // Idempotent update returns Ok(None).
        assert!(session.set_device_tier(DeviceTier::Constrained).unwrap().is_none());

        // Live update commits an incremental frame and updates rendered text.
        assert!(session.set_device_tier(DeviceTier::High).unwrap().is_some());
        assert!(
            session.render_html().contains("tier-high"),
            "expected high tier after update: {}",
            session.render_html()
        );
    }
}
