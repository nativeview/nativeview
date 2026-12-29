import Foundation
import NativeViewHost

/// Dynamic loader for the standalone `libnativeview_shortcuts` module library.
///
/// Loading the library automatically registers the Rust `Shortcuts` service on the
/// shared `libnv_runtime` router via its load-time constructor.
public final class ShortcutsModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_shortcuts` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> ShortcutsModule {
        ShortcutsModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_shortcuts` library already linked into the process.
    public static func linked() -> ShortcutsModule {
        ShortcutsModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers a fresh `Shortcuts` service instance on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_shortcuts_reregister_runtime")
    }

    /// Unregisters the `Shortcuts` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_shortcuts_unregister_runtime")
    }
}
