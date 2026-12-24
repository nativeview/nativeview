/// Process-wide headless `NvRuntimeRouterTransport` helper for standalone `impl = "rust"` Swift
/// modules (`StorageClient()`, `HttpClient()`, ...) used without a UI `NvRuntimeSession`.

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
        /// Never used as a surface: it only owns the router transport and stays for the process lifetime.
        var session: NvRuntimeSession?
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
            var found = nvProcessSymbol(probeSymbol) != nil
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
    public static func ensureAttached() -> (any NvServiceTransport)? {
        if let existing = NvServiceRegistry.shared.defaultTransport() {
            return existing
        }
        return state.withLock { s -> (any NvServiceTransport)? in
            if let existing = NvServiceRegistry.shared.defaultTransport() {
                return existing
            }
            if let cached = s.session {
                NvServiceRegistry.shared.setDefaultTransport(cached.routerTransport)
                return cached.routerTransport
            }
            // Installs its router transport as the default.
            s.session = try? NvRuntimeSession(surfaceId: 0, size: CGSize(width: 1, height: 1))
            return s.session?.routerTransport
        }
    }
}
