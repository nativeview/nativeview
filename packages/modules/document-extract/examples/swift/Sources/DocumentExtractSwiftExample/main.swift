import Foundation
import NativeViewDocumentExtractDirect
import NativeViewHost

/// Minimal wire `NvServiceTransport` for standalone execution without linking `libnv_runtime`.
/// In a NativeView app, load `DocumentExtractModule` and pass `NvRuntimeRouterTransport`.
private final class LocalDocumentExtractTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == DocumentExtractDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case DocumentExtractDirectConstants.methodDetectKind:
            var r = WireReader(request)
            let name = try r.readStr()
            _ = try r.readBytes()
            try r.requireEnd()
            let kind: DocumentKind = name.hasSuffix(".html") ? .html : .plainText
            w.putU32(kind.rawValue)
            return w.bytes
        case DocumentExtractDirectConstants.methodDetectMime:
            return Array("text/html".utf8)
        case DocumentExtractDirectConstants.methodExtractBytes:
            var r = WireReader(request)
            let name = try r.readStr()
            _ = try r.readBytes()
            _ = try ExtractOptions.decodeWire(from: &r)
            try r.requireEnd()
            try ExtractedDocument(
                name: name,
                kind: .html,
                mime: "text/html",
                text: "Lease Notice\nRent: 1,500 € & utilities.",
                pageCount: nil,
                usedOcr: false,
                truncated: false,
                warnings: []
            ).encodeWire(into: &w)
            return w.bytes
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

NvServiceRegistry.shared.setDefaultTransport(LocalDocumentExtractTransport())

// #region quickstart
let extractor = DocumentExtractClient()
let html = Array("<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>".utf8)

let kind = try extractor.detectKind(name: "notice.html", bytes: html)
precondition(kind == .html)

let mime = try extractor.detectMime(kind: kind, name: "notice.html", bytes: html)
precondition(mime == "text/html")

let opts = ExtractOptions(
    maxFileBytes: 32 * 1024 * 1024,
    maxOutputChars: 500_000,
    ocrLanguages: ["en-US"],
    enableOcr: false
)
let doc = try extractor.extractBytes(name: "notice.html", bytes: html, opts: opts)
precondition(doc.text.contains("1,500 € & utilities.") && !doc.truncated)
// #endregion quickstart

print("Swift DocumentExtractClient example passed: \(doc.mime)")
