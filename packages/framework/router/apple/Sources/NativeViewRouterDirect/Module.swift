import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_router` module library.
///
/// Loading the library automatically registers the stateful Rust `Router` service and its
/// retained `routeChanged` event sink on the shared `libnv_runtime` router.
public final class RouterModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_router` from `path` (dynamically linked against `@rpath/libnv_runtime.dylib`).
    public static func load(path: String) throws -> RouterModule {
        RouterModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_router` / `NvRouter.framework` already linked into the process.
    public static func linked() -> RouterModule {
        RouterModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers a fresh stateful `Router` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_router_reregister_runtime")
    }

    /// Unregisters the `Router` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_router_unregister_runtime")
    }
}

private let _nvRegisterRouterOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: RouterDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_router",
            envVar: "NV_ROUTER_LIB",
            probeSymbol: "nv_mod_router_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureRouterRegistered() {
    _ = _nvRegisterRouterOnce
}
