//! Pure preset metadata and trigger descriptors for the standalone Haptics showcase.

use nativeview_haptics::{HapticTrigger, ImpactStyle, NotificationHaptic, PressHaptic};

/// One selectable declarative [`PressHaptic`] preset in the showcase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HapticsPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub style: PressHaptic,
}

/// Nine tactile feedback styles spanning selection, all five impact intensities, and notifications.
pub const HAPTICS_PRESETS: [HapticsPreset; 9] = [
    HapticsPreset {
        test_id: "preset-selection",
        label: "Selection",
        style: PressHaptic::Selection,
    },
    HapticsPreset {
        test_id: "preset-impact-light",
        label: "Impact Light",
        style: PressHaptic::Impact(ImpactStyle::Light),
    },
    HapticsPreset {
        test_id: "preset-impact-medium",
        label: "Impact Medium",
        style: PressHaptic::Impact(ImpactStyle::Medium),
    },
    HapticsPreset {
        test_id: "preset-impact-heavy",
        label: "Impact Heavy",
        style: PressHaptic::Impact(ImpactStyle::Heavy),
    },
    HapticsPreset {
        test_id: "preset-impact-soft",
        label: "Impact Soft",
        style: PressHaptic::Impact(ImpactStyle::Soft),
    },
    HapticsPreset {
        test_id: "preset-impact-rigid",
        label: "Impact Rigid",
        style: PressHaptic::Impact(ImpactStyle::Rigid),
    },
    HapticsPreset {
        test_id: "preset-success",
        label: "Success",
        style: PressHaptic::Notification(NotificationHaptic::Success),
    },
    HapticsPreset {
        test_id: "preset-warning",
        label: "Warning",
        style: PressHaptic::Notification(NotificationHaptic::Warning),
    },
    HapticsPreset {
        test_id: "preset-error",
        label: "Error",
        style: PressHaptic::Notification(NotificationHaptic::Error),
    },
];

/// One selectable [`HapticTrigger`] lane in the 1-word `nv.haptic` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerOption {
    pub test_id: &'static str,
    pub label: &'static str,
    pub trigger: HapticTrigger,
}

/// All four trigger slots packed into `Haptic::packed`.
pub const TRIGGER_OPTIONS: [TriggerOption; 4] = [
    TriggerOption {
        test_id: "trigger-press",
        label: "Press Activate",
        trigger: HapticTrigger::PressActivate,
    },
    TriggerOption {
        test_id: "trigger-down",
        label: "Press Down",
        trigger: HapticTrigger::PressDown,
    },
    TriggerOption {
        test_id: "trigger-long-press",
        label: "Long Press",
        trigger: HapticTrigger::LongPress,
    },
    TriggerOption {
        test_id: "trigger-snap",
        label: "Snap (Reserved)",
        trigger: HapticTrigger::Snap,
    },
];

/// Display label for any [`PressHaptic`] preset in [`HAPTICS_PRESETS`].
#[must_use]
pub fn preset_label(style: PressHaptic) -> &'static str {
    HAPTICS_PRESETS
        .iter()
        .find(|p| p.style == style)
        .map_or("Custom", |p| p.label)
}

/// Display label for any [`HapticTrigger`] slot in [`TRIGGER_OPTIONS`].
#[must_use]
pub fn trigger_label(trigger: HapticTrigger) -> &'static str {
    TRIGGER_OPTIONS
        .iter()
        .find(|t| t.trigger == trigger)
        .map_or("Trigger", |t| t.label)
}
