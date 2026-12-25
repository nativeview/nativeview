//! Shrink-only baseline of `[INV:ui-components-public-imports]`, registered in
//! `placement::growth::RATCHET_TABLES`. Delete a row as each multi-file engine is extracted into
//! `nativeview-primitives` or `nativeview_ui::parts`.

pub const UI_PUBLIC_IMPORTS_BASELINE_FILE: &str =
    "packages/tools/arch-invariants/src/guards/ui_silos/baseline.rs";

/// Component files under `packages/framework/ui/src/components/` that still import sibling or
/// crate-private helper modules outside their own file (primarily multi-file complex engines),
/// sorted. Shrink-only: every new component file must reference only public items (`crate::parts`,
/// `nativeview_primitives`, etc.) outside its own file.
pub const UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST: &[&str] = &[
    "packages/framework/ui/src/components/command_palette/mod.rs",
    "packages/framework/ui/src/components/data_grid/view.rs",
    "packages/framework/ui/src/components/date/picker/mod.rs",
    "packages/framework/ui/src/components/date/picker/range.rs",
    "packages/framework/ui/src/components/document/preview.rs",
    "packages/framework/ui/src/components/feedback/island_toast.rs",
    "packages/framework/ui/src/components/feedback/toast/mod.rs",
    "packages/framework/ui/src/components/inputs/actions/native_button.rs",
    "packages/framework/ui/src/components/inputs/actions/pressable.rs",
    "packages/framework/ui/src/components/inputs/form_view.rs",
    "packages/framework/ui/src/components/inputs/native/slider.rs",
    "packages/framework/ui/src/components/inputs/rotary_dial/mod.rs",
    "packages/framework/ui/src/components/inputs/slider.rs",
    "packages/framework/ui/src/components/layout/dock/mod.rs",
    "packages/framework/ui/src/components/layout/keyboard/accessory.rs",
    "packages/framework/ui/src/components/layout/keyboard/sticky.rs",
    "packages/framework/ui/src/components/overlays/bottom_sheet.rs",
    "packages/framework/ui/src/components/overlays/sheet/dock.rs",
    "packages/framework/ui/src/components/overlays/sheet/mod.rs",
    "packages/framework/ui/src/components/passage_links/gutter.rs",
    "packages/framework/ui/src/components/table/cells.rs",
    "packages/framework/ui/src/components/table/mod.rs",
    "packages/framework/ui/src/components/tree_view/mod.rs",
    "packages/framework/ui/src/components/workbench/inspector.rs",
];
