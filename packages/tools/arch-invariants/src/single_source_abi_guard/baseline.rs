//! Shrink-only pre-existing allowlists for `[INV:single-source-generated-abi]`.
//!
//! All three tables are registered in `crate::placement::growth::RATCHET_TABLES` (`ShrinkOnly`)
//! and checked for staleness on every run: new entries fail `placement_tables_only_shrink`, and
//! retired entries fail `single_source_generated_abi` until removed.

/// Shrink-only Rule A allowlist: pre-existing non-generated production C/C++/ObjC files carrying
/// static `offsetof` / `__builtin_offsetof` assertions pending migration to `packages/core/abi`.
pub const RULE_A_LEGACY_FILES: &[&str] = &[
    // Pre-existing ObjC layout parity locks comparing `NvAppleText*` to generated `NvText*`.
    "packages/backends/apple/Sources/NativeViewAppleCore/nv_apple_text_core.m",
    // Pre-existing ObjC layout parity locks comparing `NvDmAppleItem` to `NvDmCItemView`.
    "packages/modules/desktop-menu/apple/Sources/NativeViewDesktopMenuAppleCore/nv_desktop_menu_apple_core.m",
    // Pre-existing C layout parity locks comparing `NvDmWinItem` to `NvDmCItemView`.
    "packages/modules/desktop-menu/windows/nv_desktop_menu_win_core.c",
    // Pre-existing internal Yoga C++ shim FFI paired with `packages/modules/layout-yoga/src/ffi.rs`.
    "packages/modules/layout-yoga/c_api/yoga_shim.cpp",
];

/// Shrink-only Rule B allowlist: pre-existing `(header_rel, type_name)` hand-written C/C++
/// definitions mirroring a Rust `#[repr(C)]` / `#[repr(<int>)]` / `#[repr(transparent)]` item.
pub const RULE_B_LEGACY_MIRRORS: &[(&str, &str)] = &[
    // Pre-existing Windows UIA C ABI (`packages/modules/accessibility/windows/src/action.rs`).
    ("packages/modules/accessibility/windows/include/nv_a11y_win.h", "NvA11yWinActionKind"),
    ("packages/modules/accessibility/windows/include/nv_a11y_win.h", "NvA11yWinAction"),
];

/// Shrink-only Rule C allowlist: `(rust_rel, struct_name)` entries permitted to invoke `offset_of!`
/// outside `packages/core/abi/`. Every entry is checked for staleness so retiring debt shrinks it.
pub const RULE_C_ALLOWED_OFFSET_OF: &[(&str, &str)] = &[
    // Internal store parity lock proving `NodeRow` matches `nativeview_abi::NvNodeRow` (`[INV:abi-repr-c-locks]`).
    ("packages/core/store/src/node/row.rs", "NodeRow"),
    ("packages/core/store/src/node/row.rs", "ChildSpan"),
    ("packages/core/store/src/node/row.rs", "NvNodeRow"),
    // Rust-only cache-line & binary wire header locks enforced by `[INV:sync-layout-locks]`.
    ("packages/framework/sync/src/doc/mod.rs", "SyncSlotMeta"),
    ("packages/framework/sync/src/presence/mod.rs", "PresenceSlotMeta"),
    ("packages/framework/sync/src/wire/presence_frame.rs", "PresenceFrameHeader"),
    ("packages/framework/sync/src/wire/presence_frame.rs", "PresenceEntryHeader"),
    // Rust-only binary window-event payload structs (no C struct mirror).
    ("packages/core/tables/src/keyboard.rs", "KeyboardInsets"),
    ("packages/core/interop/src/surface/types.rs", "SafeAreaInsets"),
    // Layout assertions verifying module POD wrappers match `spec/*.nv.rs` codegen output.
    ("packages/modules/system-env/src/lib.rs", "ThemeSnapshot"),
    ("packages/modules/system-env/src/lib.rs", "RawThemeSnapshot"),
    ("packages/modules/camera/src/lib.rs", "CameraCapabilities"),
    ("packages/modules/desktop-menu/src/lib.rs", "DesktopMenuCapabilities"),
    // Pre-existing legacy C-FFI debt (shrink-only).
    ("packages/modules/layout-yoga/src/ffi.rs", "NvYogaMeasureHook"),
    ("packages/modules/layout-yoga/src/ffi.rs", "NvYogaRect"),
    ("packages/modules/layout-yoga/src/ffi.rs", "NvYogaLayoutProps"),
    ("packages/modules/layout-yoga/src/ffi.rs", "NvYogaLayoutExt"),
];
