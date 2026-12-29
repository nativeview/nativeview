import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_math` module library
/// (`NvMath.xcframework` on iOS/macOS, `libnativeview_math.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the stateless Rust `Math` service on the
/// shared `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` /
/// `.init_array`).
public final class MathModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_math` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> MathModule {
        MathModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_math` / `NvMath.framework` already linked into the process.
    public static func linked() -> MathModule {
        MathModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers the stateless `Math` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_math_reregister_runtime")
    }

    /// Unregisters the `Math` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_math_unregister_runtime")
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
