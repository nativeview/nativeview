//! Browser [`DeviceTier`] and [`MediaEnv`] probing from `document.__nvHost.deviceTier` and
//! `document.documentElement.dataset.nvTier` (`data-nv-tier`).

use nativeview_abi::DeviceTier;
#[cfg(target_arch = "wasm32")]
pub use nativeview_backend_web::wasm::{browser_device_tier, browser_media_env, DEVICE_TIER_ATTR};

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
