import Foundation
import NativeViewHost

/// Dynamic loader for the standalone `libnativeview_motion` module library.
///
/// Loading the library automatically registers the Rust `Motion` physics/clock/drag solver
/// on the shared `libnv_runtime` router via its load-time constructor.
public final class MotionModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_motion` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> MotionModule {
        MotionModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_motion` library already linked into the process.
    public static func linked() -> MotionModule {
        MotionModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers a fresh `Motion` service instance on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_motion_reregister_runtime")
    }

    /// Unregisters the `Motion` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_motion_unregister_runtime")
    }
}
