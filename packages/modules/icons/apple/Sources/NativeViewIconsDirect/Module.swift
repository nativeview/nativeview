import Foundation
import NativeViewHost

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_icons` module library
/// (`NvIcons.xcframework` on iOS/macOS, `libnativeview_icons.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the Rust `Icons` service on the shared
/// `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` / `.init_array`).
public final class IconsModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_icons` from `path` (which dynamically links `@rpath/libnv_runtime.dylib`
    /// and auto-registers on load).
    public static func load(path: String) throws -> IconsModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return IconsModule(handle: h)
    }

    /// References a `libnativeview_icons` / `NvIcons.framework` already linked into the process.
    public static func linked() -> IconsModule {
        IconsModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Re-registers the `Icons` service on `libnv_runtime`.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_icons_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the `Icons` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_icons_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}
