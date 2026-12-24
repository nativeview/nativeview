import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_lottie` module library.
public final class LottieModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    public static func load(path: String) throws -> LottieModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return LottieModule(handle: h)
    }

    public static func linked() -> LottieModule {
        LottieModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_lottie_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_lottie_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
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
