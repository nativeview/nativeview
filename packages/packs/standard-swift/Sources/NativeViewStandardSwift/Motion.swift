import CNvAbi
import Darwin
import NativeViewSwiftUI

/// Standard SwiftUI pack declarative motion hook installer: probes `libnv_motion`'s
/// `nv_motion_install_declarative_hook` C-ABI symbol over `NvRuntimeSession`.
public enum NvStandardMotion {
    /// Exported C-ABI installer symbol of `libnv_motion`.
    public static let installSymbol = "nv_motion_install_declarative_hook"

    private typealias InstallFn = @convention(c) (
        UnsafePointer<NvRuntimeApi>?,
        NvRuntimeHandle?,
        UnsafeMutablePointer<UInt64>?
    ) -> Int32

    /// Attempts to install `libnv_motion`'s declarative tick hook onto `session`.
    ///
    /// Probes `libraryPath` when provided; otherwise probes already-loaded process symbols first
    /// (`RTLD_DEFAULT`) and falls back to `"libnv_motion.dylib"`. Returns the installed hook id,
    /// or `nil` if `libnv_motion` is unavailable or installation fails.
    @discardableResult
    public static func tryInstallDeclarativeHook(
        on session: NvRuntimeSession,
        libraryPath: String? = nil
    ) -> UInt64? {
        if let path = libraryPath, !path.isEmpty {
            return installFromLibrary(path: path, session: session)
        }
        if let sym = dlsym(UnsafeMutableRawPointer(bitPattern: -2), installSymbol) {
            return invoke(symbol: sym, session: session)
        }
        return installFromLibrary(path: "libnv_motion.dylib", session: session)
    }

    private static func installFromLibrary(path: String, session: NvRuntimeSession) -> UInt64? {
        guard let dl = dlopen(path, RTLD_NOW | RTLD_LOCAL) else { return nil }
        guard let sym = dlsym(dl, installSymbol) else {
            dlclose(dl)
            return nil
        }
        guard let hookId = invoke(symbol: sym, session: session) else {
            dlclose(dl)
            return nil
        }
        return hookId
    }

    private static func invoke(
        symbol: UnsafeMutableRawPointer,
        session: NvRuntimeSession
    ) -> UInt64? {
        let fn = unsafeBitCast(symbol, to: InstallFn.self)
        var hookId: UInt64 = 0
        guard fn(session.api, session.handle, &hookId) == Int32(NV_RUNTIME_OK.rawValue) else {
            return nil
        }
        return hookId
    }
}

public extension NvSurfaceController {
    /// Attempts to install `libnv_motion`'s declarative tick hook on this controller's session.
    @discardableResult
    func tryInstallDeclarativeMotionHook(libraryPath: String? = nil) -> UInt64? {
        NvStandardMotion.tryInstallDeclarativeHook(on: session, libraryPath: libraryPath)
    }
}
