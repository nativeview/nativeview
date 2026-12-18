import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader and runtime-configuration handle for the standalone `libnativeview_http`
/// module library (`NvHttp.xcframework` on iOS/macOS, `libnativeview_http.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the Rust `DirectHttpEngine` on the shared
/// `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` / `.init_array`).
public final class HttpModule: @unchecked Sendable {
    private typealias SetAllowLoopbackFn = @convention(c) (UInt8) -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_http` from `path` (which dynamically links `@rpath/libnv_runtime.dylib`
    /// and auto-registers on load).
    public static func load(path: String) throws -> HttpModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return HttpModule(handle: h)
    }

    /// References a `libnativeview_http` / `NvHttp.framework` already linked into the process
    /// (for apps embedding `NvHttp.xcframework` + `NvRuntime.xcframework`).
    public static func linked() -> HttpModule {
        HttpModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Toggles loopback `http://` support for local dev/test servers and re-registers the engine.
    public func setAllowLoopback(_ allow: Bool) throws {
        guard let sym = dlsym(handle, "nv_mod_http_set_allow_loopback") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: SetAllowLoopbackFn.self)
        let rc = fn(allow ? 1 : 0)
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the HTTP service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_http_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}

private let _nvRegisterHttpOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: HttpDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_http",
            envVar: "NV_HTTP_LIB",
            probeSymbol: "nv_mod_http_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureHttpRegistered() {
    _ = _nvRegisterHttpOnce
}
