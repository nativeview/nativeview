import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader and runtime-configuration handle for the standalone `libnativeview_storage`
/// module library (`NvStorage.xcframework` on iOS/macOS, `libnativeview_storage.{dylib,so}` on
/// desktop).
///
/// Loading the library automatically registers the Rust `DirectStorageEngine` on the shared
/// `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` / `.init_array`).
public final class StorageModule: @unchecked Sendable {
    private typealias SetDataDirFn = @convention(c) (UnsafePointer<UInt8>?, Int) -> Int32
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_storage` from `path` (which dynamically links `@rpath/libnv_runtime.dylib`
    /// and auto-registers on load).
    public static func load(path: String) throws -> StorageModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return StorageModule(handle: h)
    }

    /// References a `libnativeview_storage` / `NvStorage.framework` already linked into the process
    /// (for apps embedding `NvStorage.xcframework` + `NvRuntime.xcframework`).
    public static func linked() -> StorageModule {
        StorageModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Configures the on-disk WAL root directory (`nil` switches to in-memory) and re-registers
    /// a fresh `DirectStorageEngine` on `libnv_runtime`.
    public func setDataDir(_ path: String?) throws {
        guard let sym = dlsym(handle, "nv_mod_storage_set_data_dir") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: SetDataDirFn.self)
        let rc: Int32
        if let path, !path.isEmpty {
            let bytes = Array(path.utf8)
            rc = bytes.withUnsafeBufferPointer { buf in
                fn(buf.baseAddress, buf.count)
            }
        } else {
            rc = fn(nil, 0)
        }
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Re-opens and re-registers a fresh `DirectStorageEngine` on the current WAL directory.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_storage_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the storage service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_storage_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}

private let _nvRegisterStorageOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: StorageDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_storage",
            envVar: "NV_STORAGE_LIB",
            probeSymbol: "nv_mod_storage_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureStorageRegistered() {
    _ = _nvRegisterStorageOnce
}
