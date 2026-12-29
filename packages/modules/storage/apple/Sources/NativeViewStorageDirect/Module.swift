import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader and runtime-configuration handle for the standalone `libnativeview_storage`
/// module library (`NvStorage.xcframework` on iOS/macOS, `libnativeview_storage.{dylib,so}` on
/// desktop).
///
/// Loading the library automatically registers the Rust `DirectStorageEngine` on the shared
/// `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` / `.init_array`).
public final class StorageModule: @unchecked Sendable {
    private typealias SetDataDirFn = @convention(c) (UnsafePointer<UInt8>?, Int) -> Int32

    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_storage` from `path` (which dynamically links `@rpath/libnv_runtime.dylib`
    /// and auto-registers on load).
    public static func load(path: String) throws -> StorageModule {
        StorageModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_storage` / `NvStorage.framework` already linked into the process
    /// (for apps embedding `NvStorage.xcframework` + `NvRuntime.xcframework`).
    public static func linked() -> StorageModule {
        StorageModule(handle: NvDirectModuleHandle.linked())
    }

    /// Configures the on-disk WAL root directory (`nil` switches to in-memory) and re-registers
    /// a fresh `DirectStorageEngine` on `libnv_runtime`.
    public func setDataDir(_ path: String?) throws {
        guard let sym = handle.symbol("nv_mod_storage_set_data_dir") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: SetDataDirFn.self)
        let rc: Int32
        if var path, !path.isEmpty {
            rc = path.withUTF8 { buf in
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
        try handle.reregister(symbol: "nv_mod_storage_reregister_runtime")
    }

    /// Unregisters the storage service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_storage_unregister_runtime")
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
