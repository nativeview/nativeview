import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_charts` module library.
public final class ChartsModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    public static func load(path: String) throws -> ChartsModule {
        ChartsModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    public static func linked() -> ChartsModule {
        ChartsModule(handle: NvDirectModuleHandle.linked())
    }

    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_charts_reregister_runtime")
    }

    public func unregister() {
        handle.unregister(symbol: "nv_mod_charts_unregister_runtime")
    }
}

private let _nvRegisterChartsOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: ChartsDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_charts",
            envVar: "NV_CHARTS_DYLIB",
            probeSymbol: "nv_mod_charts_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureChartsRegistered() {
    _ = _nvRegisterChartsOnce
}
