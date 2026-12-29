import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Dynamic loader for the standalone `libnativeview_document_extract` module library
/// (`NvDocumentExtract.xcframework` on iOS/macOS, `libnativeview_document_extract.{dylib,so}` on desktop).
///
/// Loading the library automatically registers the stateless Rust `DocumentExtract` service on the
/// shared `libnv_runtime` router via its load-time constructor (`__DATA,__mod_init_func` /
/// `.init_array`).
public final class DocumentExtractModule: @unchecked Sendable {
    private let handle: NvDirectModuleHandle

    private init(handle: NvDirectModuleHandle) {
        self.handle = handle
    }

    /// Loads `libnativeview_document_extract` from `path` (which dynamically links
    /// `@rpath/libnv_runtime.dylib` and auto-registers on load).
    public static func load(path: String) throws -> DocumentExtractModule {
        DocumentExtractModule(handle: try NvDirectModuleHandle.load(path: path))
    }

    /// References a `libnativeview_document_extract` / `NvDocumentExtract.framework` already
    /// linked into the process.
    public static func linked() -> DocumentExtractModule {
        DocumentExtractModule(handle: NvDirectModuleHandle.linked())
    }

    /// Re-registers the stateless `DocumentExtract` service on `libnv_runtime`.
    public func reregister() throws {
        try handle.reregister(symbol: "nv_mod_document_extract_reregister_runtime")
    }

    /// Unregisters the `DocumentExtract` service from `libnv_runtime` and drains active leases.
    public func unregister() {
        handle.unregister(symbol: "nv_mod_document_extract_unregister_runtime")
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
