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
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/BinValue.swift", "NvBinValue"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/BinValue.swift", "NvBinValueError"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/BinValue.swift", "NvBinValueTag"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/BinValue.swift", "NvBinValueView"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/ChannelClient.swift", "NvChannelClient"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/DirectArena.swift", "NvDirectArena"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/DirectArena.swift", "NvDirectFfiError"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/DirectValueEncoding.swift", "NvDirectEncodable"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/DirectValueEncoding.swift", "NvDirectPropsBuilder"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/DirectWriters.swift", "NvDirectPropsWriter"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/EventTypes.swift", "NvEvent"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/EventTypes.swift", "NvEventKind"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/EventTypes.swift", "NvEventPayload"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/EventTypes.swift", "NvGestureDisposition"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/InterfaceResolver.swift", "NvInterfaceResolutionSource"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/InterfaceResolver.swift", "NvInterfaceResolver"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/InterfaceResolver.swift", "NvResolvedInterface"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/InterfaceResolver.swift", "NvStaticInterfaceTable"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/Session.swift", "NvRuntimeError"),
    ("packages/backends/watchos/Sources/NativeViewWatchOS/Runtime/Session.swift", "NvRuntimeSession"),
];
