import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_sync` module library
/// (`NvSync.xcframework` on iOS/macOS, `libnativeview_sync.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the stateful Rust `Sync` service and its push
/// event sink on the shared `libnv_runtime` router via its load-time constructor.
public final class SyncModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_sync` from `path` (dynamically linked against `@rpath/libnv_runtime.dylib`).
    public static func load(path: String) throws -> SyncModule {
        SyncModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_sync` / `NvSync.framework` already linked into the process.
    public static func linked() -> SyncModule {
        SyncModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers a fresh stateful `Sync` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_sync_reregister_runtime")
    }

    /// Unregisters the `Sync` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_sync_unregister_runtime")
    }
}

private let _nvRegisterSyncOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: SyncDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_sync",
            envVar: "NV_SYNC_LIB",
            probeSymbol: "nv_mod_sync_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureSyncRegistered() {
    _ = _nvRegisterSyncOnce
}
