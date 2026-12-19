import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_graph_layout` module library.
///
/// Loading the library automatically registers the Rust `GraphLayout` service on the
/// shared `libnv_runtime` router via its load-time constructor.
public final class GraphLayoutModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_graph_layout` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> GraphLayoutModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return GraphLayoutModule(handle: h)
    }

    /// References a `libnativeview_graph_layout` library already linked into the process.
    public static func linked() -> GraphLayoutModule {
        GraphLayoutModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Re-registers the `GraphLayout` service on `libnv_runtime`.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_graph_layout_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the `GraphLayout` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_graph_layout_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}

private let _nvRegisterGraphLayoutOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: GraphLayoutDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_graph_layout",
            envVar: "NV_GRAPH_LAYOUT_DYLIB",
            probeSymbol: "nv_mod_graph_layout_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureGraphLayoutRegistered() {
    _ = _nvRegisterGraphLayoutOnce
}
