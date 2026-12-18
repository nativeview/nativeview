import CNvAbi
import Darwin
import Foundation
import NativeViewClipboardApple
import NativeViewHost
import XCTest

/// In-memory wire-level `NvServiceTransport` implementing the Clipboard wire contract to test
/// `ClipboardClient(transport:)` end-to-end without touching OS pasteboards.
private final class MemoryClipboardTransport: NvServiceTransport, @unchecked Sendable {
    struct State {
        var text: String?
        var rich: RichClipboardPayload?
        var png: [UInt8]?
        var files: [String]?
        var callCount: Int = 0
    }
    let state = NvLockedState(State())

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == ClipboardDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        return try state.withLock { s -> [UInt8] in
            s.callCount += 1
            switch methodId {
            case ClipboardDirectConstants.method_readText,
                 ClipboardDirectConstants.method_readTextAsync:
                guard let t = s.text else { return [0] }
                return [1] + Array(t.utf8)
            case ClipboardDirectConstants.method_writeText,
                 ClipboardDirectConstants.method_writeTextAsync:
                guard let t = String(bytes: request, encoding: .utf8) else {
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
                if t.utf8.contains(0) {
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
                s.text = t
                s.rich = nil
                s.png = nil
                s.files = nil
                return []
            case ClipboardDirectConstants.method_hasText:
                var w = WireWriter()
                w.putBool(!(s.text?.isEmpty ?? true))
                return w.bytes
            case ClipboardDirectConstants.method_clear:
                s.text = nil
                s.rich = nil
                s.png = nil
                s.files = nil
                return []
            case ClipboardDirectConstants.method_readRich,
                 ClipboardDirectConstants.method_readRichAsync:
                var w = WireWriter()
                if let r = s.rich {
                    w.putBool(true)
                    try r.encodeWire(into: &w)
                } else {
                    w.putBool(false)
                }
                return w.bytes
            case ClipboardDirectConstants.method_writeRich,
                 ClipboardDirectConstants.method_writeRichAsync:
                var r = WireReader(request)
                let payload = try RichClipboardPayload.decodeWire(from: &r)
                try r.requireEnd()
                if payload.plainText == nil && payload.html == nil && payload.rtf == nil {
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
                s.rich = payload
                s.text = payload.plainText
                return []
            case ClipboardDirectConstants.method_hasFormat:
                var r = WireReader(request)
                let raw = try r.readU8()
                try r.requireEnd()
                let fmt = try ClipboardFormat.decodeRaw(raw)
                let present: Bool
                switch fmt {
                case .plainText: present = s.text != nil || s.rich?.plainText != nil
                case .html: present = s.rich?.html != nil
                case .rtf: present = s.rich?.rtf != nil
                case .imagePng: present = s.png != nil
                case .fileList: present = s.files != nil
                }
                var w = WireWriter()
                w.putBool(present)
                return w.bytes
            case ClipboardDirectConstants.method_readImagePng,
                 ClipboardDirectConstants.method_readImagePngAsync:
                guard let png = s.png else { return [0] }
                return [1] + png
            case ClipboardDirectConstants.method_writeImagePng,
                 ClipboardDirectConstants.method_writeImagePngAsync:
                s.png = request
                return []
            case ClipboardDirectConstants.method_readFiles,
                 ClipboardDirectConstants.method_readFilesAsync:
                var w = WireWriter()
                if let files = s.files {
                    w.putBool(true)
                    w.putU32(UInt32(files.count))
                    for f in files { try w.putStr(f) }
                } else {
                    w.putBool(false)
                }
                return w.bytes
            case ClipboardDirectConstants.method_writeFiles,
                 ClipboardDirectConstants.method_writeFilesAsync:
                var r = WireReader(request)
                let n = Int(try r.readU32())
                var files: [String] = []
                for _ in 0..<n { files.append(try r.readStr()) }
                try r.requireEnd()
                if files.isEmpty { throw DirectError.status(ModStatus.invalidArg.rawValue) }
                s.files = files
                return []
            default:
                throw DirectError.status(ModStatus.unsupported.rawValue)
            }
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try Task.checkCancellation()
        return try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

final class ClipboardClientTests: XCTestCase {
    func testInProcessClientCallsApplePasteboardDirectlyWithZeroFfiHop() async throws {
        let pbName = "io.github.nativeview.test.client.\(getpid()).\(UUID().uuidString)"
        let host = AppleClipboardHost(pasteboardName: pbName)
        let client = ClipboardClient(inProcess: host)

        try client.clear()
        XCTAssertFalse(try client.hasText())
        XCTAssertNil(try client.readText())

        try client.writeText(text: "hello from Swift ClipboardClient 🚀")
        XCTAssertTrue(try client.hasText())
        XCTAssertEqual(try client.readText(), "hello from Swift ClipboardClient 🚀")

        try await client.writeTextAsync(text: "async swift client")
        let asyncRead = try await client.readTextAsync()
        XCTAssertEqual(asyncRead, "async swift client")

        let rich = RichClipboardPayload(
            plainText: "Rich Swift",
            html: "<b>Rich Swift</b>",
            rtf: #"{\rtf1\ansi Rich}"#
        )
        try client.writeRich(payload: rich)
        XCTAssertTrue(try client.hasFormat(format: .html))
        XCTAssertEqual(try client.readRich(), rich)

        try client.clear()
        XCTAssertFalse(try client.hasText())
    }

    func testTransportClientRoundTripsAllPayloadShapesAndErrors() async throws {
        let transport = MemoryClipboardTransport()
        let client = ClipboardClient(transport: transport)

        XCTAssertFalse(try client.hasText())
        XCTAssertNil(try client.readText())

        try client.writeText(text: "wire-text-\u{FEFF}-🚀")
        XCTAssertTrue(try client.hasText())
        XCTAssertEqual(try client.readText(), "wire-text-\u{FEFF}-🚀")
        let wireTextAsync = try await client.readTextAsync()
        XCTAssertEqual(wireTextAsync, "wire-text-\u{FEFF}-🚀")

        let rich = RichClipboardPayload(plainText: "p", html: "<i>h</i>", rtf: nil)
        try client.writeRich(payload: rich)
        XCTAssertTrue(try client.hasFormat(format: .html))
        XCTAssertFalse(try client.hasFormat(format: .rtf))
        XCTAssertEqual(try client.readRich(), rich)
        let wireRichAsync = try await client.readRichAsync()
        XCTAssertEqual(wireRichAsync, rich)

        let png: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3]
        try await client.writeImagePngAsync(png: png)
        XCTAssertTrue(try client.hasFormat(format: .imagePng))
        XCTAssertEqual(try client.readImagePng(), png)
        let wirePngAsync = try await client.readImagePngAsync()
        XCTAssertEqual(wirePngAsync, png)

        try client.writeFiles(paths: ["/tmp/a.txt", "/tmp/b.png"])
        XCTAssertTrue(try client.hasFormat(format: .fileList))
        let wireFilesAsync = try await client.readFilesAsync()
        XCTAssertEqual(wireFilesAsync, ["/tmp/a.txt", "/tmp/b.png"])

        // Error propagation over wire transport.
        XCTAssertThrowsError(try client.writeText(text: "bad\0nul")) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }

        try client.clear()
        XCTAssertFalse(try client.hasText())
        XCTAssertGreaterThan(transport.state.withLock { $0.callCount }, 10)
    }
}
