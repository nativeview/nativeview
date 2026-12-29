import Foundation
import NativeViewHost

/// Dynamic loader for the standalone `libnativeview_vault` module library.
///
/// Loading the library automatically registers the Rust `Vault` service on the shared
/// `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` / `.init_array`).
public final class VaultModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_vault` from `path` (dynamically linking `@rpath/libnv_runtime.dylib`).
    public static func load(path: String) throws -> VaultModule {
        VaultModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_vault` / `NvVault.framework` already linked into the process.
    public static func linked() -> VaultModule {
        VaultModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers the `Vault` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_vault_reregister_runtime")
    }

    /// Unregisters the `Vault` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_vault_unregister_runtime")
    }
}
