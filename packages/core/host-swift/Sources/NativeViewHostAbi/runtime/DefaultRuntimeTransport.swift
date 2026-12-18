/// Process-wide headless `NvRuntimeRouterTransport` helper for standalone `impl = "rust"` Swift
/// modules (`StorageClient()`, `HttpClient()`, ...) used without a SwiftUI `NvRuntimeSession`.

import CNvAbi
import Foundation
import NativeViewHost

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Lazily attaches one shared headless `libnv_runtime` router transport when an `impl = "rust"`
/// module is used in a fresh app that has not created a UI `NvRuntimeSession`.
public enum NvDefaultRuntimeTransport {
    private struct State: @unchecked Sendable {
        var api: UnsafePointer<NvRuntimeApi>?
        var handle: NvRuntimeHandle?
        var transport: NvRuntimeRouterTransport?
        var loadedLibs: Set<String> = []
    }

    private static let state = NvLockedState(State())

    /// Lazily loads a per-module `impl = "rust"` native library (`lib<libStem>.{dylib,so}`) and
    /// attaches a default runtime transport if none is active yet. Respects `clear()`.
    @discardableResult
    public static func ensureRustModuleLoaded(
        libStem: String,
        envVar: String,
        probeSymbol: String
    ) -> Bool {
        guard !NvServiceRegistry.shared.isDefaultsCleared else { return false }
        let already = state.withLock { $0.loadedLibs.contains(libStem) }
        if !already {
            #if canImport(Darwin)
            let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
            #else
            let rtldDefault: UnsafeMutableRawPointer? = nil
            #endif
            var found = dlsym(rtldDefault, probeSymbol) != nil
            if !found {
                var candidates: [String] = []
                if let env = ProcessInfo.processInfo.environment[envVar], !env.isEmpty {
                    candidates.append(env)
                }
                #if canImport(Darwin)
                candidates.append("@rpath/lib\(libStem).dylib")
                candidates.append("lib\(libStem).dylib")
                #else
                candidates.append("lib\(libStem).so")
                #endif
                for path in candidates {
                    if dlopen(path, RTLD_NOW | RTLD_GLOBAL) != nil {
                        found = true
                        break
                    }
                }
            }
            if found {
                state.withLock { _ = $0.loadedLibs.insert(libStem) }
            }
        }
        return ensureAttached() != nil
    }

    /// Returns `NvServiceRegistry.shared.defaultTransport()` if set; otherwise creates one shared
    /// headless runtime surface on the linked `libnv_runtime` and installs its router transport.
    @discardableResult
    public static func ensureAttached(
        api explicitApi: UnsafePointer<NvRuntimeApi>? = nil
    ) -> (any NvServiceTransport)? {
        if let existing = NvServiceRegistry.shared.defaultTransport() {
            return existing
        }
        return state.withLock { s -> (any NvServiceTransport)? in
            if let existing = NvServiceRegistry.shared.defaultTransport() {
                return existing
            }
            if let cached = s.transport {
                NvServiceRegistry.shared.setDefaultTransport(cached)
                return cached
            }
            guard let api = explicitApi ?? probeLinkedRuntimeApi() else {
                return nil
            }
            var cfg = NvRuntimeConfig(
                surface_id: 0, width: 1, height: 1, scale_factor: 1, flags: 0, _reserved: 0
            )
            guard let handle = api.pointee.create(&cfg) else {
                return nil
            }
            let tx = NvRuntimeRouterTransport(api: api, handle: handle)
            s.api = api
            s.handle = handle
            s.transport = tx
            NvServiceRegistry.shared.setDefaultTransport(tx)
            return tx
        }
    }

    private static func probeLinkedRuntimeApi() -> UnsafePointer<NvRuntimeApi>? {
        #if canImport(Darwin)
        let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
        #else
        let rtldDefault: UnsafeMutableRawPointer? = nil
        #endif
        guard let sym = dlsym(rtldDefault, "nv_runtime_get_interface") else {
            return nil
        }
        typealias GetIface = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        guard let api = unsafeBitCast(sym, to: GetIface.self)(NV_RUNTIME_ABI_VERSION) else {
            return nil
        }
        let a = api.pointee
        guard a.abi_version == NV_RUNTIME_ABI_VERSION,
              Int(a.struct_size) == MemoryLayout<NvRuntimeApi>.size,
              a.schema_hash == NV_RUNTIME_SCHEMA_HASH,
              nv_runtime_api_slots_complete(api) != 0 else {
            return nil
        }
        return api
    }
}
