//! Progressive soft-navigation policy ([`SoftNavigationPolicy`]) for [`super::WebBootPlan`].

use serde::{Deserialize, Serialize};

use super::{WebBootPlan, WebHydrationMode};

/// Controls progressive client-side soft navigation for SSR/SSG HTML documents.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SoftNavigationPolicy {
    /// Default: enabled automatically for [`WebHydrationMode::Static`] and
    /// [`WebHydrationMode::IslandsOnly`], and disabled for [`WebHydrationMode::Full`]
    /// (where the full client router owns navigation).
    #[default]
    Auto,
    /// Force progressive soft navigation on regardless of hydration mode.
    Enabled,
    /// Disable progressive soft navigation (standard full-page reloads).
    Disabled,
}

impl SoftNavigationPolicy {
    /// Returns `true` when progressive soft navigation should be active for `mode`.
    #[inline]
    #[must_use]
    pub const fn is_enabled_for(self, mode: WebHydrationMode) -> bool {
        match self {
            Self::Auto => matches!(
                mode,
                WebHydrationMode::Static | WebHydrationMode::IslandsOnly
            ),
            Self::Enabled => true,
            Self::Disabled => false,
        }
    }
}

impl WebBootPlan {
    /// Builder: overrides the [`SoftNavigationPolicy`].
    #[must_use]
    pub const fn with_soft_navigation(mut self, policy: SoftNavigationPolicy) -> Self {
        self.soft_navigation = policy;
        self
    }

    /// Returns `true` when progressive soft navigation is active for this boot plan's
    /// [`WebBootPlan::hydration_mode`].
    #[inline]
    #[must_use]
    pub const fn soft_navigation_enabled(&self) -> bool {
        self.soft_navigation.is_enabled_for(self.hydration_mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{AssetManifest, AssetRecord};

    #[test]
    fn policy_matrix_covers_all_hydration_modes() {
        assert!(!SoftNavigationPolicy::Auto.is_enabled_for(WebHydrationMode::Full));
        assert!(SoftNavigationPolicy::Auto.is_enabled_for(WebHydrationMode::Static));
        assert!(SoftNavigationPolicy::Auto.is_enabled_for(WebHydrationMode::IslandsOnly));

        for mode in [
            WebHydrationMode::Full,
            WebHydrationMode::Static,
            WebHydrationMode::IslandsOnly,
        ] {
            assert!(SoftNavigationPolicy::Enabled.is_enabled_for(mode));
            assert!(!SoftNavigationPolicy::Disabled.is_enabled_for(mode));
        }
    }

    #[test]
    fn boot_plan_constructors_default_to_auto_and_allow_override() {
        let full = WebBootPlan::new("/");
        assert_eq!(full.soft_navigation, SoftNavigationPolicy::Auto);
        assert!(!full.soft_navigation_enabled());

        let static_plan = WebBootPlan::static_document("/");
        assert_eq!(static_plan.soft_navigation, SoftNavigationPolicy::Auto);
        assert!(static_plan.soft_navigation_enabled());

        let islands_plan = WebBootPlan::islands_only("/");
        assert_eq!(islands_plan.soft_navigation, SoftNavigationPolicy::Auto);
        assert!(islands_plan.soft_navigation_enabled());

        let manifest = AssetManifest::new(AssetRecord {
            path: "assets/app.123456.js".into(),
            hash: "123456".into(),
            raw_bytes: 128,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        });
        let from_manifest = WebBootPlan::from_manifest(&manifest, "/");
        assert_eq!(from_manifest.soft_navigation, SoftNavigationPolicy::Auto);
        assert!(!from_manifest.soft_navigation_enabled());

        let forced_on = full.with_soft_navigation(SoftNavigationPolicy::Enabled);
        assert!(forced_on.soft_navigation_enabled());

        let forced_off = static_plan.with_soft_navigation(SoftNavigationPolicy::Disabled);
        assert!(!forced_off.soft_navigation_enabled());
    }

    #[test]
    fn policy_serde_roundtrips() {
        for policy in [
            SoftNavigationPolicy::Auto,
            SoftNavigationPolicy::Enabled,
            SoftNavigationPolicy::Disabled,
        ] {
            let json = serde_json::to_string(&policy).expect("serialize");
            let parsed: SoftNavigationPolicy = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(parsed, policy);
        }
    }
}
