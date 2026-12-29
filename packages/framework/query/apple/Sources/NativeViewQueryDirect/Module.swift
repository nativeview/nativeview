import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_query` module library.
///
/// Loading the library automatically registers the stateful Rust `Query` service (with EXT-2
/// off-thread async HTTP RPC transport and EXT-3 `slotsChanged` push events) on `libnv_runtime`.
public final class QueryModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_query` from `path` (dynamically linked against `@rpath/libnv_runtime.dylib`).
    public static func load(path: String) throws -> QueryModule {
        QueryModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_query` / `NvQuery.framework` already linked into the process.
    public static func linked() -> QueryModule {
        QueryModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers a fresh stateful `Query` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_query_reregister_runtime")
    }

    /// Unregisters the `Query` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_query_unregister_runtime")
    }
}

private let _nvRegisterQueryOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: QueryDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_query",
            envVar: "NV_QUERY_LIB",
            probeSymbol: "nv_mod_query_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureQueryRegistered() {
    _ = _nvRegisterQueryOnce
}
