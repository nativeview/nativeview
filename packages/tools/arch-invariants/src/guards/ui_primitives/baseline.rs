//! Shrink-only baselines of `[INV:ui-composes-primitives]`, registered in
//! `placement::growth::RATCHET_TABLES`. Delete a row with its bypass.

pub const UI_PRIMITIVES_BASELINE_FILE: &str =
    "packages/tools/arch-invariants/src/guards/ui_primitives/baseline.rs";

/// `(ui file, primitive widget)` of components that hand-roll a widget
/// `nativeview_primitives::<widget>` already provides, sorted.
pub const UI_BYPASSES_PRIMITIVES_ALLOWLIST: &[(&str, &str)] = &[
    ("packages/framework/ui/src/components/feedback/tooltip.rs", "tooltip"),
    ("packages/framework/ui/src/components/inputs/form_view.rs", "field"),
    ("packages/framework/ui/src/components/inputs/forms.rs", "checkbox"),
    ("packages/framework/ui/src/components/inputs/forms.rs", "switch"),
    ("packages/framework/ui/src/components/inputs/radio.rs", "radio_group"),
    ("packages/framework/ui/src/components/inputs/range_slider.rs", "slider"),
    ("packages/framework/ui/src/components/inputs/slider/mod.rs", "slider"),
    ("packages/framework/ui/src/components/layout/collapsible.rs", "collapsible"),
    ("packages/framework/ui/src/components/layout/disclosure.rs", "accordion"),
    ("packages/framework/ui/src/components/layout/tabs.rs", "tabs"),
    ("packages/framework/ui/src/components/overlays/dialog.rs", "dialog"),
    ("packages/framework/ui/src/components/overlays/hover_card.rs", "hover_card"),
    ("packages/framework/ui/src/components/overlays/mod.rs", "popover"),
    ("packages/framework/ui/src/components/selection/combobox.rs", "combobox"),
    ("packages/framework/ui/src/components/selection/select.rs", "select"),
];

/// Shadow primitive files under `packages/framework/docs/src/primitives/`, sorted.
pub const DOCS_SHADOW_PRIMITIVES_ALLOWLIST: &[&str] = &[
    "packages/framework/docs/src/primitives/demo.rs",
    "packages/framework/docs/src/primitives/lang.rs",
    "packages/framework/docs/src/primitives/mod.rs",
    "packages/framework/docs/src/primitives/module.rs",
    "packages/framework/docs/src/primitives/popover.rs",
    "packages/framework/docs/src/primitives/qr.rs",
    "packages/framework/docs/src/primitives/rustdoc.rs",
    "packages/framework/docs/src/primitives/search_field.rs",
    "packages/framework/docs/src/primitives/stage.rs",
    "packages/framework/docs/src/primitives/surface.rs",
    "packages/framework/docs/src/primitives/tabs.rs",
    "packages/framework/docs/src/primitives/zoom.rs",
];
