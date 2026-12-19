import Foundation
import NativeViewHost
import NativeViewHostAbi

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Dynamic loader for the standalone `libnativeview_document_extract` module library
/// (`NvDocumentExtract.xcframework` on iOS/macOS, `libnativeview_document_extract.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the stateless Rust `DocumentExtract` service on the
/// shared `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` /
/// `.init_array`).
public final class DocumentExtractModule: @unchecked Sendable {
    private typealias ReregisterFn = @convention(c) () -> Int32
    private typealias UnregisterFn = @convention(c) () -> Void

    private let handle: UnsafeMutableRawPointer?

    private init(handle: UnsafeMutableRawPointer?) {
        self.handle = handle
    }

    /// Loads `libnativeview_document_extract` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> DocumentExtractModule {
        guard let h = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return DocumentExtractModule(handle: h)
    }

    /// References a `libnativeview_document_extract` / `NvDocumentExtract.framework` already
    /// linked into the process.
    public static func linked() -> DocumentExtractModule {
        DocumentExtractModule(handle: dlopen(nil, RTLD_NOW | RTLD_LOCAL))
    }

    /// Re-registers the stateless `DocumentExtract` service on `libnv_runtime`.
    public func reregister() throws {
        guard let sym = dlsym(handle, "nv_mod_document_extract_reregister_runtime") else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let fn = unsafeBitCast(sym, to: ReregisterFn.self)
        let rc = fn()
        if rc != ModStatus.ok.rawValue {
            throw DirectError.status(rc)
        }
    }

    /// Unregisters the `DocumentExtract` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        guard let sym = dlsym(handle, "nv_mod_document_extract_unregister_runtime") else { return }
        let fn = unsafeBitCast(sym, to: UnregisterFn.self)
        fn()
    }
}

private let _nvRegisterDocumentExtractOnce: Void = {
    NvServiceRegistry.shared.registerDefaultModuleLoader(for: DocumentExtractDirectConstants.serviceId) {
        _ = NvDefaultRuntimeTransport.ensureRustModuleLoaded(
            libStem: "nativeview_document_extract",
            envVar: "NV_DOCUMENT_EXTRACT_LIB",
            probeSymbol: "nv_mod_document_extract_unregister_runtime"
        )
    }
}()

@inline(__always)
internal func _nvEnsureDocumentExtractRegistered() {
    _ = _nvRegisterDocumentExtractOnce
}
