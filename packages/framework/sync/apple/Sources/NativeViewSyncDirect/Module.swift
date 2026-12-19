import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_sync` module library
/// (`NvSync.xcframework` on iOS/macOS, `libnativeview_sync.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the stateful Rust `Sync` service and its push
/// event sink on the shared `libnv_runtime` router via its load-time constructor.
public final class SyncModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_sync` from `path` (dynamically linked against `@rpath/libnv_runtime.dylib`).
    public static func load(path: String) throws -> SyncModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return SyncModule(handle: h)
    }

    /// References a `libnativeview_sync` / `NvSync.framework` already linked into the process.
    public static func linked() -> SyncModule {
        SyncModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Re-registers a fresh stateful `Sync` service on `libnv_runtime`.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_sync_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the `Sync` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_sync_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}

private let _nvRegisterSyncOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: SyncDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_sync",
            envVar: "NV_SYNC_LIB",
            probeSymbol: "nv_mod_sync_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureSyncRegistered() {
    _ = _nvRegisterSyncOnce
}
