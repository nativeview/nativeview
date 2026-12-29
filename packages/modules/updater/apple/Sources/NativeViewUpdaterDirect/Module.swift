import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for `libnativeview_updater` (`NvUpdater.xcframework` / `libnativeview_updater.dylib`).
public final class UpdaterModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    public static func load(path: String) throws -> UpdaterModule {
        UpdaterModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    public static func linked() -> UpdaterModule {
        UpdaterModule(handle: .linked())
    }

    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_updater_reregister_runtime")
    }

    public func unregister() {
        handle.unregister(symbol: "nv_mod_updater_unregister_runtime")
    }
}
