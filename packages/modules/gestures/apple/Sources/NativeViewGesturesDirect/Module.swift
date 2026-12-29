import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_gestures` module library.
public final class GesturesModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    public static func load(path: String) throws -> GesturesModule {
        GesturesModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    public static func linked() -> GesturesModule {
        GesturesModule(handle: NvDirectModuleHandle.linked())
    }

    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_gestures_reregister_runtime")
    }

    public func unregister() {
        handle.unregister(symbol: "nv_mod_gestures_unregister_runtime")
    }
}

private let _nvRegisterGesturesOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: GesturesDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_gestures",
            envVar: "NV_GESTURES_DYLIB",
            probeSymbol: "nv_mod_gestures_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureGesturesRegistered() {
    _ = _nvRegisterGesturesOnce
}
