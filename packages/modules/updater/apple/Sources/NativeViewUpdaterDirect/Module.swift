import Foundation
import NativeViewHost
import NativeViewHostAbi
#if canImport(Darwin)
import Darwin
#endif

/// Dynamic loader for `libnativeview_updater` (`NvUpdater.xcframework` / `libnativeview_updater.dylib`).
public final class UpdaterModule: @unchecked Sendable {
    private let handle: UnsafeMutableRawPointer?
    private init(handle: UnsafeMutableRawPointer?) { self.handle = handle }

    public static func load(path: String) throws -> UpdaterModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else { throw DirectError.status(ModStatus.ioError.rawValue) }
        return UpdaterModule(handle: h)
    }

    public static func linked() -> UpdaterModule { UpdaterModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL)) }

    public func reregister() throws {
        typealias Fn = @convention(c) () -> Int32
        guard let sym = dlsym(handle, "nv_mod_updater_reregister_runtime") else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        let rc = unsafeBitCast(sym, to: Fn.self)()
        if rc != ModStatus.ok.rawValue { throw DirectError.status(rc) }
    }

    public func unregister() {
        typealias Fn = @convention(c) () -> Void
        guard let sym = dlsym(handle, "nv_mod_updater_unregister_runtime") else { return }
        unsafeBitCast(sym, to: Fn.self)()
    }
}
