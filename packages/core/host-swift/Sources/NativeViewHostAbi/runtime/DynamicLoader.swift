/// Dynamic loader for `libnv_runtime` (`NV_RUNTIME_LIB`), shared by Swift module tests and
/// live runtime integration suites to exercise `NvRuntimeRouterTransport` without duplicating
/// `dlopen` / `dlsym` boilerplate.

import CNvAbi
import Foundation

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Owned handle to a dynamically loaded `libnv_runtime` and its validated `NvRuntimeApi` vtable.
public final class NvRuntimeLibrary: @unchecked Sendable {
    private let dlHandle: UnsafeMutableRawPointer
    public let api: UnsafePointer<NvRuntimeApi>

    private init(dlHandle: UnsafeMutableRawPointer, api: UnsafePointer<NvRuntimeApi>) {
        self.dlHandle = dlHandle
        self.api = api
    }

    deinit {
        dlclose(dlHandle)
    }

    /// Loads `libnv_runtime` from the path in `envVar` (default `NV_RUNTIME_LIB`), returning `nil`
    /// when the environment variable is unset or empty.
    public static func openFromEnv(_ envVar: String = "NV_RUNTIME_LIB") -> NvRuntimeLibrary? {
        guard let path = ProcessInfo.processInfo.environment[envVar], !path.isEmpty else {
            return nil
        }
        return open(path: path)
    }

    /// Loads `libnv_runtime` from `path` and validates its `NvRuntimeApi` vtable.
    public static func open(path: String) -> NvRuntimeLibrary? {
        guard let handle = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            return nil
        }
        guard let sym = dlsym(handle, "nv_runtime_get_interface") else {
            dlclose(handle)
            return nil
        }
        typealias GetIfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        let fn = unsafeBitCast(sym, to: GetIfaceFn.self)
        guard let api = fn(NV_RUNTIME_ABI_VERSION) else {
            dlclose(handle)
            return nil
        }
        guard nv_runtime_api_slots_complete(api) != 0,
              api.pointee.abi_version == NV_RUNTIME_ABI_VERSION,
              api.pointee.struct_size == UInt32(MemoryLayout<NvRuntimeApi>.size),
              api.pointee.schema_hash == NV_RUNTIME_SCHEMA_HASH
        else {
            dlclose(handle)
            return nil
        }
        return NvRuntimeLibrary(dlHandle: handle, api: api)
    }

    /// Creates a new live runtime surface handle; pair with `destroySession(_:)`.
    public func createSession(
        surfaceId: UInt32 = 1,
        width: Float = 800,
        height: Float = 600,
        scaleFactor: Float = 1
    ) -> NvRuntimeHandle? {
        var cfg = NvRuntimeConfig(
            surface_id: surfaceId,
            width: width,
            height: height,
            scale_factor: scaleFactor,
            flags: 0,
            _reserved: 0
        )
        return api.pointee.create(&cfg)
    }

    /// Destroys a session handle created by `createSession`.
    public func destroySession(_ handle: NvRuntimeHandle) {
        api.pointee.destroy(handle)
    }
}
