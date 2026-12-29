/// Shared dynamic-library handle for standalone `impl = "rust"` Direct-FFI Swift modules
/// (`libnativeview_<module>.{dylib,so}` or statically linked `Nv<Module>.xcframework`).

import Foundation

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Thread-safe loader and symbol dispatcher for a standalone Direct-FFI Rust module library.
///
/// Intentionally keeps loaded images resident for the process lifetime because module load-time
/// constructors register static service vtables on `libnv_runtime`.
public final class NvDirectModuleHandle: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private static let sharedLinked: NvDirectModuleHandle = {
        #if canImport(Darwin)
        let h = dlopen(nil, RTLD_NOW | RTLD_LOCAL) ?? UnsafeMutableRawPointer(bitPattern: -2)
        #else
        let h = dlopen(nil, RTLD_NOW | RTLD_LOCAL)
        #endif
        return NvDirectModuleHandle(handle: h)
    }()

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Dynamically loads a standalone module library from `path`.
    /// Throws `DirectError.status(ModStatus.invalidArg.rawValue)` if `path` contains an embedded
    /// NUL byte, or `DirectError.status(ModStatus.ioError.rawValue)` if `dlopen` fails.
    public static func load(path: String) throws -> NvDirectModuleHandle {
        guard !path.utf8.contains(0) else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return NvDirectModuleHandle(handle: h)
    }

    /// References a module library already linked into the current process image.
    public static func linked() -> NvDirectModuleHandle {
        sharedLinked
    }

    /// Resolves a raw C symbol from this library handle (`nil` when absent).
    public func symbol(_ name: String) -> UnsafeMutableRawPointer? {
        dlsym(handle, name)
    }

    /// Invokes a zero-argument C re-registration symbol returning `NvModStatus` (`Int32`).
    /// Throws `DirectError.status(ModStatus.unsupported.rawValue)` when `symbol` is absent,
    /// or `DirectError.status(rc)` when the symbol returns a non-OK status.
    public func reregister(symbol name: String) throws {
        guard let sym = dlsym(handle, name) else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Invokes a zero-argument C unregistration symbol if present.
    public func unregister(symbol name: String) {
        guard let sym = dlsym(handle, name) else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}
