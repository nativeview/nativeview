import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_lottie` module library.
public final class LottieModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    public static func load(path: String) throws -> LottieModule {
        LottieModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    public static func linked() -> LottieModule {
        LottieModule(handle: NvDirectModuleHandle.linked())
    }

    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_lottie_reregister_runtime")
    }

    public func unregister() {
        handle.unregister(symbol: "nv_mod_lottie_unregister_runtime")
    }
}

private let _nvRegisterLottieOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: LottieDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_lottie",
            envVar: "NV_LOTTIE_DYLIB",
            probeSymbol: "nv_mod_lottie_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureLottieRegistered() {
    _ = _nvRegisterLottieOnce
}
