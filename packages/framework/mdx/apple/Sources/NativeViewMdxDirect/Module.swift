import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_mdx` module library.
public final class MdxModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    public static func load(path: String) throws -> MdxModule {
        MdxModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    public static func linked() -> MdxModule {
        MdxModule(handle: NvDirectModuleHandle.linked())
    }

    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_mdx_reregister_runtime")
    }

    public func unregister() {
        handle.unregister(symbol: "nv_mod_mdx_unregister_runtime")
    }
}

private let _nvRegisterMdxOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: MdxDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_mdx",
            envVar: "NV_MDX_DYLIB",
            probeSymbol: "nv_mod_mdx_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureMdxRegistered() {
    _ = _nvRegisterMdxOnce
}
