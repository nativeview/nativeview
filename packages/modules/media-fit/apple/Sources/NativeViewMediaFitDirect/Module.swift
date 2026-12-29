import Foundation
import NativeViewHost

/// Dynamic loader for the standalone `libnativeview_media_fit` module library
/// (`NvMediaFit.xcframework` on iOS/macOS, `libnativeview_media_fit.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the stateless Rust `MediaFit` service on the
/// shared `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` /
/// `.init_array`).
public final class MediaFitModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_media_fit` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> MediaFitModule {
        MediaFitModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_media_fit` / `NvMediaFit.framework` already linked into the
    /// process.
    public static func linked() -> MediaFitModule {
        MediaFitModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers the stateless `MediaFit` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_media_fit_reregister_runtime")
    }

    /// Unregisters the `MediaFit` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_media_fit_unregister_runtime")
    }
}
