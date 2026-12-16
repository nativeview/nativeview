//! Universal adaptive boot policy (`AdaptiveBootPolicy`) and inline `<script data-nv-device-tier>`
//! browser capability probe for [`WebBootPlan`].

use serde::{Deserialize, Serialize};

pub use nativeview_tables::DeviceTier;

use crate::manifest::{contains_header_control_chars, escape_attr};

use super::{SpeculationPolicy, WebBootPlan};

/// Synchronous universal capability probe (`< 600` bytes).
///
/// Computes `"constrained" | "standard" | "high"` across:
/// 1. Chromium explicit signals (`navigator.connection`, `navigator.deviceMemory`).
/// 2. Universal Safari/Firefox fallback (`performance.getEntriesByType("navigation")[0]`
///    empirical HTML throughput, `navigator.hardwareConcurrency`, and
///    `matchMedia("(prefers-reduced-motion)")`).
///
/// Stores the tier on `document.__nvHost.deviceTier` and `document.documentElement.dataset.nvTier`.
pub(crate) const ADAPTIVE_PROBE_PREFIX_JS: &str = r#"try{let d=document,{connection:c,deviceMemory:m,hardwareConcurrency:h}=navigator,t=1,e,l,r,p;t=m<3?0:c?c.saveData||(e=c.effectiveType)&&e!="4g"||(l=c.downlink)<2||(r=c.rtt)>250?0:(e||l>=5)&&!(r>99)&&m>3?2:1:(p=performance.getEntriesByType("navigation")[0],r=p&&(l=p.responseEnd-p.responseStart)>=1&&(e=p.transferSize)>1023?e/l:0,r>0&&r<307||h<3?0:h>7&&r>1535&&!matchMedia?.("(prefers-reduced-motion)").matches?2:1);(d.__nvHost??={}).deviceTier=d.documentElement.dataset.nvTier=["constrained","standard","high"][t]"#;

/// Appended inside `try{...}catch{}` when `SpeculationPolicy` is active so `"constrained"`
/// clients immediately drop `<script type="speculationrules">`.
pub(crate) const ADAPTIVE_SPEC_SUPPRESS_JS: &str =
    r#";if(!t)for(p of d.querySelectorAll("[type=speculationrules]"))p.remove()"#;

/// Policy controlling emission of the inline `<script data-nv-device-tier>` capability probe.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AdaptiveBootPolicy {
    /// Default: emit the universal `<script data-nv-device-tier>` probe in `<head>`.
    #[default]
    Enabled,
    /// Do not emit the `<script data-nv-device-tier>` probe.
    Disabled,
    /// Force a specific [`DeviceTier`] without probing browser APIs (useful for testing or
    /// server-authoritative overrides).
    Force(DeviceTier),
}

impl AdaptiveBootPolicy {
    /// Renders `<script data-nv-device-tier ...>...</script>`, or `None` when disabled.
    ///
    /// When `script_nonce` is non-empty and free of ASCII control characters, emits a CSP
    /// `nonce="..."` attribute on the `<script>` tag.
    #[must_use]
    pub fn script_tag(self, script_nonce: Option<&str>) -> Option<String> {
        self.script_tag_with_speculation(script_nonce, true)
    }

    pub(crate) fn script_tag_with_speculation(
        self,
        script_nonce: Option<&str>,
        suppress_speculation: bool,
    ) -> Option<String> {
        let nonce_attr = format_nonce_attr(script_nonce);
        match self {
            Self::Disabled => None,
            Self::Enabled => {
                let tail = if suppress_speculation {
                    ADAPTIVE_SPEC_SUPPRESS_JS
                } else {
                    ""
                };
                Some(format!(
                    "<script data-nv-device-tier{nonce_attr}>{ADAPTIVE_PROBE_PREFIX_JS}{tail}}}catch{{}}</script>"
                ))
            }
            Self::Force(tier) => {
                let name = tier.as_str();
                let body = if suppress_speculation && tier == DeviceTier::Constrained {
                    format!(
                        r#"try{{let d=document;(d.__nvHost??={{}}).deviceTier=d.documentElement.dataset.nvTier="{name}";d.querySelector("[type=speculationrules]")?.remove()}}catch{{}}"#
                    )
                } else {
                    format!(
                        r#"try{{let d=document;(d.__nvHost??={{}}).deviceTier=d.documentElement.dataset.nvTier="{name}"}}catch{{}}"#
                    )
                };
                Some(format!(
                    "<script data-nv-device-tier{nonce_attr}>{body}</script>"
                ))
            }
        }
    }
}

fn format_nonce_attr(script_nonce: Option<&str>) -> String {
    match script_nonce
        .map(str::trim)
        .filter(|s| !s.is_empty() && !contains_header_control_chars(s))
    {
        Some(nonce) => format!(" nonce=\"{}\"", escape_attr(nonce)),
        None => String::new(),
    }
}

impl WebBootPlan {
    /// Builder: overrides the [`AdaptiveBootPolicy`] controlling `<script data-nv-device-tier>`.
    #[must_use]
    pub const fn with_adaptive_boot(mut self, policy: AdaptiveBootPolicy) -> Self {
        self.adaptive_boot = policy;
        self
    }

    /// Applies a server-determined [`DeviceTier`] (e.g. from `ClientHintsSnapshot::device_tier()`).
    ///
    /// When `tier == DeviceTier::Constrained`, disables [`SpeculationPolicy`] and causes
    /// non-critical manifest preloads (secondary chunks and external fonts) to be skipped.
    pub fn apply_device_tier(&mut self, tier: DeviceTier) -> &mut Self {
        self.device_tier = Some(tier);
        if tier == DeviceTier::Constrained {
            self.speculation = SpeculationPolicy::Disabled;
        }
        self
    }

    /// Builder: adapts this boot plan for a server-determined [`DeviceTier`].
    ///
    /// When `tier == DeviceTier::Constrained`, disables [`SpeculationPolicy`] and skips
    /// non-critical manifest preloads (secondary chunks and external fonts) automatically.
    #[must_use]
    pub fn for_device_tier(mut self, tier: DeviceTier) -> Self {
        self.apply_device_tier(tier);
        self
    }

    /// Renders the optional `<script data-nv-device-tier>` block for this plan, attaching a CSP
    /// `nonce` attribute when `script_nonce` is provided.
    #[must_use]
    pub fn adaptive_boot_script_tag(&self, script_nonce: Option<&str>) -> Option<String> {
        let has_spec = !matches!(self.speculation, SpeculationPolicy::Disabled);
        self.adaptive_boot
            .script_tag_with_speculation(script_nonce, has_spec)
    }

    #[inline]
    pub(super) const fn is_constrained(&self) -> bool {
        matches!(self.device_tier, Some(DeviceTier::Constrained))
    }
}
