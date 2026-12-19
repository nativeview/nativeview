import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_router` module library.
///
/// Loading the library automatically registers the stateful Rust `Router` service and its
/// retained `routeChanged` event sink on the shared `libnv_runtime` router.
public final class RouterModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_router` from `path` (dynamically linked against `@rpath/libnv_runtime.dylib`).
    public static func load(path: String) throws -> RouterModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return RouterModule(handle: h)
    }

    /// References a `libnativeview_router` / `NvRouter.framework` already linked into the process.
    public static func linked() -> RouterModule {
        RouterModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Re-registers a fresh stateful `Router` service on `libnv_runtime`.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_router_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the `Router` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_router_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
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
