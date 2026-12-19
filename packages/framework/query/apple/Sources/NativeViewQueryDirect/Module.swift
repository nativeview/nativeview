import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_query` module library.
///
/// Loading the library automatically registers the stateful Rust `Query` service (with EXT-2
/// off-thread async HTTP RPC transport and EXT-3 `slotsChanged` push events) on `libnv_runtime`.
public final class QueryModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_query` from `path` (dynamically linked against `@rpath/libnv_runtime.dylib`).
    public static func load(path: String) throws -> QueryModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return QueryModule(handle: h)
    }

    /// References a `libnativeview_query` / `NvQuery.framework` already linked into the process.
    public static func linked() -> QueryModule {
        QueryModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Re-registers a fresh stateful `Query` service on `libnv_runtime`.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_query_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the `Query` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_query_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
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
