//! Shrink-only baseline of `[INV:no-duplicate-host-runtime]`, registered in
//! `placement::growth::RATCHET_TABLES`.

pub const DUPLICATE_HOST_RUNTIME_FILE: &str =
    "packages/tools/arch-invariants/src/host_runtimes/duplicates/baseline.rs";

/// `(file, declared type)` of every existing redeclaration, sorted. Delete a row with its
/// duplicate.
pub const DUPLICATE_HOST_RUNTIME_ALLOWLIST: &[(&str, &str)] = &[
    ("packages/backends/android/src/main/java/io/github/nativeview/android/internal/NvFontSettings.java", "NvFontSettings"),
    ("packages/backends/apple/include/nv/apple/scroll_sync.h", "ScrollPrepareRect"),
    ("packages/backends/apple/include/nv/apple/support.h", "NodeKind"),
    ("packages/backends/apple/include/nv/apple/table_plugin.h", "NativeViewComponent"),
    ("packages/backends/apple/include/nv/apple/table_plugin.h", "PaintComponent"),
    ("packages/backends/compose/src/main/kotlin/io/github/nativeview/compose/NvScene.kt", "NvTextStyle"),
];
