import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_svg` module library.
public final class SvgModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    public static func load(path: String) throws -> SvgModule {
        SvgModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    public static func linked() -> SvgModule {
        SvgModule(handle: NvDirectModuleHandle.linked())
    }

    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_svg_reregister_runtime")
    }

    public func unregister() {
        handle.unregister(symbol: "nv_mod_svg_unregister_runtime")
    }
}

private let _nvRegisterSvgOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: SvgDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_svg",
            envVar: "NV_SVG_DYLIB",
            probeSymbol: "nv_mod_svg_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureSvgRegistered() {
    _ = _nvRegisterSvgOnce
}
