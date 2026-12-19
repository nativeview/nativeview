import CNvAbi
import Foundation
import NativeViewDocumentExtractDirect
import NativeViewHost
import NativeViewHostAbi
import XCTest

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private func findRepoRoot() -> URL? {
    var dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    for _ in 0..<8 {
        if FileManager.default.fileExists(atPath: dir.appendingPathComponent("Cargo.lock").path) {
            return dir
        }
        dir.deleteLastPathComponent()
    }
    return nil
}

private func defaultOpts() -> ExtractOptions {
    ExtractOptions(
        maxFileBytes: 32 * 1024 * 1024,
        maxOutputChars: 500_000,
        ocrLanguages: ["en-US"],
        enableOcr: false
    )
}

final class DocumentExtractClientTests: XCTestCase {
    func testLiveRuntimeDocumentExtractClient() async throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_DOCUMENT_EXTRACT_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? env["NV_DOCUMENT_EXTRACT_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_document_extract.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build document-extract` to run live libnv_runtime DocumentExtractClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed: \(dlerror().map { String(cString: $0) } ?? "unknown")")
            return
        }
        let docMod = try DocumentExtractModule.load(path: modulePath)

        guard let getApiSym = dlsym(rtLib, "nv_runtime_get_interface") else {
            XCTFail("nv_runtime_get_interface missing from libnv_runtime")
            return
        }
        let getApi = unsafeBitCast(getApiSym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getApi(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 390
        cfg.height = 844
        cfg.scale_factor = 2
        cfg.flags = 0
        guard let runtimeHandle = api.pointee.create(&cfg) else {
            XCTFail("nv_runtime create returned nil handle")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            docMod.unregister()
        }
        let client = DocumentExtractClient(transport: router)

        let html = Array("<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>".utf8)

        // 1. detectKind & detectMime
        let kind = try client.detectKind(name: "notice.html", bytes: html)
        XCTAssertEqual(kind, .html)
        XCTAssertEqual(try client.detectMime(kind: kind, name: "notice.html", bytes: html), "text/html")
        XCTAssertEqual(try client.detectKind(name: "upload.bin", bytes: Array("%PDF-1.7\n".utf8)), .pdf)

        // 2. extractBytes (sync)
        let doc = try client.extractBytes(name: "notice.html", bytes: html, opts: defaultOpts())
        XCTAssertEqual(doc.kind, .html)
        XCTAssertEqual(doc.mime, "text/html")
        XCTAssertTrue(doc.text.contains("1,500 € & utilities."))
        XCTAssertFalse(doc.truncated)

        // 3. maxFileBytes error
        let tinyOpts = ExtractOptions(
            maxFileBytes: 8,
            maxOutputChars: 500_000,
            ocrLanguages: ["en-US"],
            enableOcr: false
        )
        XCTAssertThrowsError(try client.extractBytes(name: "notice.html", bytes: html, opts: tinyOpts))

        // 4. extractBytesAsync (EXT-2 async dispatch)
        let asyncDoc = try await client.extractBytesAsync(name: "notice.html", bytes: html, opts: defaultOpts())
        XCTAssertEqual(asyncDoc.text, doc.text)
        XCTAssertEqual(asyncDoc.kind, .html)

        // 5. extractFileAsync on real temporary file
        let tmpUrl = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv_doc_extract_swift_\(UUID().uuidString).md")
        try "# Notes\n\nExtracted from disk.\n".write(to: tmpUrl, atomically: true, encoding: .utf8)
        defer { try? FileManager.default.removeItem(at: tmpUrl) }

        let fileDoc = try await client.extractFileAsync(path: tmpUrl.path, opts: defaultOpts())
        XCTAssertEqual(fileDoc.kind, .markdown)
        XCTAssertTrue(fileDoc.text.contains("Extracted from disk."))

        // 6. Malformed wire rejected
        XCTAssertThrowsError(
            try router.invokeSync(
                serviceId: DocumentExtractDirectConstants.serviceId,
                methodId: DocumentExtractDirectConstants.methodDetectKind,
                request: [0xFF, 0xFF]
            )
        )
    }
}
