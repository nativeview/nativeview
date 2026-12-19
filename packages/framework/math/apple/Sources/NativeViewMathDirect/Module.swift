import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_math` module library
/// (`NvMath.xcframework` on iOS/macOS, `libnativeview_math.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the stateless Rust `Math` service on the
/// shared `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` /
/// `.init_array`).
public final class MathModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_math` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> MathModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return MathModule(handle: h)
    }

    /// References a `libnativeview_math` / `NvMath.framework` already linked into the process.
    public static func linked() -> MathModule {
        MathModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Re-registers the stateless `Math` service on `libnv_runtime`.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_math_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the `Math` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_math_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}

private let _nvRegisterMathOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: MathDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_math",
            envVar: "NV_MATH_LIB",
            probeSymbol: "nv_mod_math_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureMathRegistered() {
    _ = _nvRegisterMathOnce
}
