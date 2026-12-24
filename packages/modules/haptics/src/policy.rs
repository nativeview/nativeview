//! Single-source Android/Chromium web PWM vibration patterns (`HAPTICS_WEB_POLICY`).
//!
//! `navigator.vibrate(pattern)` only exposes on/off millisecond intervals, never motor amplitude
//! or sharpness. Like the Pulsar web SDK, each style encodes perceived intensity and crispness
//! via PWM duty-cycle micro-pulses (`[on, off, on, ...]`), generated into
//! `packages/modules/haptics/web/js/nv_haptics_web_policy.generated.js` by `cargo xtask codegen abi`
//! (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Single-source Android/Chromium web PWM vibration timing patterns in milliseconds.
    pub policy HAPTICS_WEB_POLICY = "haptics-web" in PolicyHome::Module("haptics"), consumers [
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/haptics/web/js/",
        },
    ];
    /// Crisp micro-tick for selection changes.
    pub const SELECTION_MS: [u16; 1] = [5];
    /// Clean light impact tap.
    pub const IMPACT_LIGHT_MS: [u16; 1] = [8];
    /// Medium-high duty-cycle PWM pulse (~75% duty) for firm medium impact.
    pub const IMPACT_MEDIUM_MS: [u16; 3] = [14, 6, 8];
    /// Sustained high-energy PWM pulse for heavy impact.
    pub const IMPACT_HEAVY_MS: [u16; 3] = [28, 6, 16];
    /// Low duty-cycle cushioned PWM micro-pulse (~33% duty) for soft impact.
    pub const IMPACT_SOFT_MS: [u16; 3] = [4, 8, 4];
    /// Tight high-duty PWM double-pulse for sharp rigid impact.
    pub const IMPACT_RIGID_MS: [u16; 3] = [18, 4, 10];
    /// Rising crisp confirmation pattern for success notification.
    pub const NOTIFICATION_SUCCESS_MS: [u16; 5] = [10, 36, 16, 6, 10];
    /// Even double pulse for warning notification.
    pub const NOTIFICATION_WARNING_MS: [u16; 3] = [18, 36, 18];
    /// Urgent triple pulse for error notification.
    pub const NOTIFICATION_ERROR_MS: [u16; 5] = [24, 24, 24, 24, 32];
    /// Ascending snap-on PWM pattern for toggle-on transitions.
    pub const INTERACTION_TOGGLE_ON_MS: [u16; 3] = [6, 10, 14];
    /// Descending settle-off PWM pattern for toggle-off transitions.
    pub const INTERACTION_TOGGLE_OFF_MS: [u16; 3] = [12, 10, 5];
    /// Distinct deep double-pulse confirmation for long-press recognition.
    pub const INTERACTION_LONG_PRESS_MS: [u16; 3] = [22, 8, 22];
}

// Core's own ticks (press-drag-release over a menu) feel like the same selection and impact.
const _: () = {
    use nativeview_engine::tracker::ScrubHaptic;
    assert!(ScrubHaptic::Selection.vibration_ms() == SELECTION_MS[0]);
    assert!(ScrubHaptic::Impact.vibration_ms() == IMPACT_LIGHT_MS[0]);
};
