import Foundation
import NativeViewHost

/// Dynamic loader for the standalone `libnativeview_icons` module library
/// (`NvIcons.xcframework` on iOS/macOS, `libnativeview_icons.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the Rust `Icons` service on the shared
/// `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` / `.init_array`).
public final class IconsModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_icons` from `path` (which dynamically links `@rpath/libnv_runtime.dylib`
    /// and auto-registers on load).
    public static func load(path: String) throws -> IconsModule {
        IconsModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_icons` / `NvIcons.framework` already linked into the process.
    public static func linked() -> IconsModule {
        IconsModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers the `Icons` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_icons_reregister_runtime")
    }

    /// Unregisters the `Icons` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_icons_unregister_runtime")
    }
}
