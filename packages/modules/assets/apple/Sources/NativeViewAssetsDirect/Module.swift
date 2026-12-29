import Foundation
import NativeViewHost

/// Dynamic loader for the standalone `libnativeview_assets` module library.
///
/// Loading the library automatically registers the Rust `Assets` service on the shared
/// `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` / `.init_array`).
public final class AssetsModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_assets` from `path` (dynamically linking `@rpath/libnv_runtime.dylib`).
    public static func load(path: String) throws -> AssetsModule {
        AssetsModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_assets` / `NvAssets.framework` already linked into the process.
    public static func linked() -> AssetsModule {
        AssetsModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers the `Assets` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_assets_reregister_runtime")
    }

    /// Unregisters the `Assets` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_assets_unregister_runtime")
    }
}
