import Foundation
import NativeViewHost

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_media_fit` module library
/// (`NvMediaFit.xcframework` on iOS/macOS, `libnativeview_media_fit.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the stateless Rust `MediaFit` service on the
/// shared `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` /
/// `.init_array`).
public final class MediaFitModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_media_fit` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> MediaFitModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return MediaFitModule(handle: h)
    }

    /// References a `libnativeview_media_fit` / `NvMediaFit.framework` already linked into the
    /// process.
    public static func linked() -> MediaFitModule {
        MediaFitModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Re-registers the stateless `MediaFit` service on `libnv_runtime`.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_media_fit_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the `MediaFit` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_media_fit_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}
