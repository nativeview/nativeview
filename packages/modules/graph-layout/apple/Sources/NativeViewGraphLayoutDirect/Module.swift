import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_graph_layout` module library.
///
/// Loading the library automatically registers the Rust `GraphLayout` service on the
/// shared `libnv_runtime` router via its load-time constructor.
public final class GraphLayoutModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_graph_layout` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> GraphLayoutModule {
        GraphLayoutModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_graph_layout` library already linked into the process.
    public static func linked() -> GraphLayoutModule {
        GraphLayoutModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers the `GraphLayout` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_graph_layout_reregister_runtime")
    }

    /// Unregisters the `GraphLayout` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_graph_layout_unregister_runtime")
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
