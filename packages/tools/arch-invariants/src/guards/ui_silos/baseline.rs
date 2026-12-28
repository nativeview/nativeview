//! Shrink-only baseline of `[INV:ui-components-public-imports]`, registered in
//! `placement::growth::RATCHET_TABLES`. Delete a row as each multi-file engine is extracted into
//! `nativeview-primitives` or `nativeview_ui::parts`.

pub const UI_PUBLIC_IMPORTS_BASELINE_FILE: &str =
    "packages/tools/arch-invariants/src/guards/ui_silos/baseline.rs";

/// Component files under `packages/framework/ui/src/components/` that still import sibling or
/// crate-private helper modules outside their own file (multi-file complex engines), sorted.
/// Shrink-only: every new component file must reference only public items (`crate::parts`,
/// `nativeview_primitives`, etc.) outside its own file.
pub const UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST: &[&str] = &[
    "packages/framework/ui/src/components/command_palette/mod.rs",
    "packages/framework/ui/src/components/data_grid/view.rs",
    "packages/framework/ui/src/components/feedback/toast/mod.rs",
    "packages/framework/ui/src/components/inputs/native/slider.rs",
    "packages/framework/ui/src/components/overlays/sheet/mod.rs",
];
