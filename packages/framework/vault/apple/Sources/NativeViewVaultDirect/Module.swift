import Foundation
import NativeViewHost

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_vault` module library.
///
/// Loading the library automatically registers the Rust `Vault` service on the shared
/// `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` / `.init_array`).
public final class VaultModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_vault` from `path` (dynamically linking `@rpath/libnv_runtime.dylib`).
    public static func load(path: String) throws -> VaultModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return VaultModule(handle: h)
    }

    /// References a `libnativeview_vault` / `NvVault.framework` already linked into the process.
    public static func linked() -> VaultModule {
        VaultModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Re-registers the `Vault` service on `libnv_runtime`.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_vault_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the `Vault` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_vault_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}
