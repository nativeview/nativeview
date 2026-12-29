import Foundation
import NativeViewHost

/// Dynamic loader for the standalone `libnativeview_tv` module library.
///
/// Loading the library automatically registers the Rust `Tv` spatial focus service on the
/// shared `libnv_runtime` router via its load-time constructor.
public final class TvModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_tv` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> TvModule {
        TvModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_tv` library already linked into the process.
    public static func linked() -> TvModule {
        TvModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers a fresh `Tv` service instance on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_tv_reregister_runtime")
    }

    /// Unregisters the `Tv` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_tv_unregister_runtime")
    }
}
