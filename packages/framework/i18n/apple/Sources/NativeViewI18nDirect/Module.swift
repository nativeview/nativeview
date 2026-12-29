import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_i18n` module library.
public final class I18nModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    public static func load(path: String) throws -> I18nModule {
        I18nModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    public static func linked() -> I18nModule {
        I18nModule(handle: NvDirectModuleHandle.linked())
    }

    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_i18n_reregister_runtime")
    }

    public func unregister() {
        handle.unregister(symbol: "nv_mod_i18n_unregister_runtime")
    }
}

private let _nvRegisterI18nOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: I18nDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_i18n",
            envVar: "NV_I18N_DYLIB",
            probeSymbol: "nv_mod_i18n_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureI18nRegistered() {
    _ = _nvRegisterI18nOnce
}
