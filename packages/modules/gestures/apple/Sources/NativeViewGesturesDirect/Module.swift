import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_gestures` module library.
public final class GesturesModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    public static func load(path: String) throws -> GesturesModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return GesturesModule(handle: h)
    }

    public static func linked() -> GesturesModule {
        GesturesModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_gestures_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_gestures_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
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
