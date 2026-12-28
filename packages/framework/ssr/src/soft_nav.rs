//! Progressive soft-navigation forwarding between [`SsrPageOptions`], [`WebBootPlan`], and
//! `nativeview_backend_web::SsrSoftNavigation`.

use nativeview_backend_web::SsrSoftNavigation;
use nativeview_web_delivery::boot_plan::{DeviceTier, SoftNavigationPolicy, SpeculationPolicy};

use crate::options::SsrPageOptions;

impl SsrPageOptions {
    /// Overrides the [`SoftNavigationPolicy`] for this page (forwarded into [`Self::boot_plan`]
    /// when configured).
    pub fn with_soft_navigation(mut self, policy: SoftNavigationPolicy) -> Self {
        self.generated = None;
        self.soft_navigation = policy;
        if let Some(ref mut plan) = self.boot_plan {
            plan.soft_navigation = policy;
        }
        self
    }

    pub(crate) const fn ssr_soft_navigation(&self) -> SsrSoftNavigation {
        match self.soft_navigation {
            SoftNavigationPolicy::Auto => SsrSoftNavigation::Auto,
            SoftNavigationPolicy::Enabled => SsrSoftNavigation::Enabled,
            SoftNavigationPolicy::Disabled => SsrSoftNavigation::Disabled,
        }
    }

    pub(crate) fn disable_speculation_rules(&self) -> bool {
        self.device_tier == Some(DeviceTier::Constrained)
            || self
                .boot_plan
                .as_ref()
                .is_some_and(|p| p.speculation == SpeculationPolicy::Disabled)
    }
}

#[cfg(test)]
mod tests {
    use nativeview_backend_web::WebBackend;
    use nativeview_view::Text;
    use nativeview_web_delivery::boot_plan::{
        SoftNavigationPolicy, SpeculationPolicy, WebBootPlan, WebHydrationMode,
    };

    use crate::{ClientHintsSnapshot, ReactiveSsr, SsrPageOptions};

    #[test]
    fn soft_navigation_forwards_from_page_options_and_boot_plan() {
        // Default Full mode: Auto disables soft navigation.
        let full = SsrPageOptions::new("Full", WebBackend::new);
        assert_eq!(full.soft_navigation, SoftNavigationPolicy::Auto);
        let full_html = ReactiveSsr::render_to_string(&full, || Text("Full")).expect("render");
        assert!(!full_html.contains("data-nv-soft-nav"));

        // Static mode: Auto enables soft navigation + speculationrules (emitted once).
        let static_page = SsrPageOptions::new("Static", WebBackend::new)
            .with_boot_plan(WebBootPlan::static_document("/"));
        assert_eq!(static_page.soft_navigation, SoftNavigationPolicy::Auto);
        let static_html =
            ReactiveSsr::render_to_string(&static_page, || Text("Static")).expect("render");
        assert!(static_html.contains("data-nv-soft-nav"), "{static_html}");
        assert!(static_html.contains("data-nv-reader-enhance"), "{static_html}");
        assert_eq!(
            static_html.matches("type=\"speculationrules\"").count(),
            1,
            "{static_html}"
        );

        // Explicit opt-out on boot plan is preserved when attached to SsrPageOptions.
        let plan_off = WebBootPlan::islands_only("/")
            .with_soft_navigation(SoftNavigationPolicy::Disabled)
            .with_speculation(SpeculationPolicy::Disabled);
        let page_off = SsrPageOptions::new("Off", WebBackend::new).with_boot_plan(plan_off);
        assert_eq!(page_off.soft_navigation, SoftNavigationPolicy::Disabled);
        let off_html = ReactiveSsr::render_to_string(&page_off, || Text("Off")).expect("render");
        assert!(!off_html.contains("data-nv-soft-nav"), "{off_html}");
        assert!(!off_html.contains("type=\"speculationrules\""), "{off_html}");

        // Explicit opt-in on Full mode enables soft navigation.
        let full_on = SsrPageOptions::new("FullOn", WebBackend::new)
            .with_soft_navigation(SoftNavigationPolicy::Enabled);
        let full_on_html =
            ReactiveSsr::render_to_string(&full_on, || Text("On")).expect("render");
        assert!(full_on_html.contains("data-nv-soft-nav"), "{full_on_html}");

        // Constrained device tier suppresses speculationrules even when soft nav is active.
        let hints = ClientHintsSnapshot::from_headers([("Save-Data", "on")]);
        let constrained = SsrPageOptions::new("Constrained", WebBackend::new)
            .with_hydration_mode(WebHydrationMode::Static)
            .with_client_hints(&hints);
        let constrained_html =
            ReactiveSsr::render_to_string(&constrained, || Text("Low")).expect("render");
        assert!(constrained_html.contains("data-nv-soft-nav"));
        assert!(!constrained_html.contains("type=\"speculationrules\""));
    }
}
