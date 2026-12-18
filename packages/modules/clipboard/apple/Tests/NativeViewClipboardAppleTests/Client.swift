import CNvAbi
import Darwin
import Foundation
import NativeViewClipboardApple
import NativeViewHost
import NativeViewHostAbi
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
            case ClipboardDirectConstants.methodReadText,
                 ClipboardDirectConstants.methodReadTextAsync:
                guard let t = s.text else { return [0] }
                return [1] + Array(t.utf8)
            case ClipboardDirectConstants.methodWriteText,
                 ClipboardDirectConstants.methodWriteTextAsync:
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
            case ClipboardDirectConstants.methodHasText:
                var w = WireWriter()
                w.putBool(!(s.text?.isEmpty ?? true))
                return w.bytes
            case ClipboardDirectConstants.methodClear:
                s.text = nil
                s.rich = nil
                s.png = nil
                s.files = nil
                return []
            case ClipboardDirectConstants.methodReadRich,
                 ClipboardDirectConstants.methodReadRichAsync:
                var w = WireWriter()
                if let r = s.rich {
                    w.putBool(true)
                    try r.encodeWire(into: &w)
                } else {
                    w.putBool(false)
                }
                return w.bytes
            case ClipboardDirectConstants.methodWriteRich,
                 ClipboardDirectConstants.methodWriteRichAsync:
                var r = WireReader(request)
                let payload = try RichClipboardPayload.decodeWire(from: &r)
                try r.requireEnd()
                if payload.plainText == nil && payload.html == nil && payload.rtf == nil {
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
                s.rich = payload
                s.text = payload.plainText
                return []
            case ClipboardDirectConstants.methodHasFormat:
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
            case ClipboardDirectConstants.methodReadImagePng,
                 ClipboardDirectConstants.methodReadImagePngAsync:
                guard let png = s.png else { return [0] }
                return [1] + png
            case ClipboardDirectConstants.methodWriteImagePng,
                 ClipboardDirectConstants.methodWriteImagePngAsync:
                s.png = request
                return []
            case ClipboardDirectConstants.methodReadFiles,
                 ClipboardDirectConstants.methodReadFilesAsync:
                var w = WireWriter()
                if let files = s.files {
                    w.putBool(true)
                    w.putU32(UInt32(files.count))
                    for f in files { try w.putStr(f) }
                } else {
                    w.putBool(false)
                }
                return w.bytes
            case ClipboardDirectConstants.methodWriteFiles,
                 ClipboardDirectConstants.methodWriteFilesAsync:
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
        let client = ClipboardClient(provider: host)

        try client.clear()
        XCTAssertFalse(try client.hasText())
        XCTAssertNil(try client.readText())

        try client.writeText("hello from Swift ClipboardClient 🚀")
        XCTAssertTrue(try client.hasText())
        XCTAssertEqual(try client.readText(), "hello from Swift ClipboardClient 🚀")

        try await client.writeTextAsync("async swift client")
        let asyncRead = try await client.readTextAsync()
        XCTAssertEqual(asyncRead, "async swift client")

        let rich = RichClipboardPayload(
            plainText: "Rich Swift",
            html: "<b>Rich Swift</b>",
            rtf: #"{\rtf1\ansi Rich}"#
        )
        try client.writeRich(rich)
        XCTAssertTrue(try client.hasFormat(.html))
        XCTAssertEqual(try client.readRich(), rich)

        // Finding 17 regression: pre-cancelled Task must fail with Cancelled without invoking host.
        let preCancelled = Task { () -> Bool in
            withUnsafeCurrentTask { $0?.cancel() }
            do {
                _ = try await client.readTextAsync()
                return false
            } catch DirectError.status(let code) {
                return code == ModStatus.cancelled.rawValue
            } catch {
                return false
            }
        }
        let sawCancelled = await preCancelled.value
        XCTAssertTrue(sawCancelled, "pre-cancelled in-process async call must throw DirectError.status(cancelled)")

        try client.clear()
        XCTAssertFalse(try client.hasText())
    }

    func testMockTransportClientRoundTripsAllPayloadShapesAndErrors() async throws {
        let transport = MemoryClipboardTransport()
        let client = ClipboardClient(transport: transport)

        XCTAssertFalse(try client.hasText())
        XCTAssertNil(try client.readText())

        try client.writeText("wire-text-\u{FEFF}-🚀")
        XCTAssertTrue(try client.hasText())
        XCTAssertEqual(try client.readText(), "wire-text-\u{FEFF}-🚀")
        let wireTextAsync = try await client.readTextAsync()
        XCTAssertEqual(wireTextAsync, "wire-text-\u{FEFF}-🚀")

        let rich = RichClipboardPayload(plainText: "p", html: "<i>h</i>", rtf: nil)
        try client.writeRich(rich)
        XCTAssertTrue(try client.hasFormat(.html))
        XCTAssertFalse(try client.hasFormat(.rtf))
        XCTAssertEqual(try client.readRich(), rich)
        let wireRichAsync = try await client.readRichAsync()
        XCTAssertEqual(wireRichAsync, rich)

        let png: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3]
        try await client.writeImagePngAsync(png)
        XCTAssertTrue(try client.hasFormat(.imagePng))
        XCTAssertEqual(try client.readImagePng(), png)
        let wirePngAsync = try await client.readImagePngAsync()
        XCTAssertEqual(wirePngAsync, png)

        try client.writeFiles(["/tmp/a.txt", "/tmp/b.png"])
        XCTAssertTrue(try client.hasFormat(.fileList))
        let wireFilesAsync = try await client.readFilesAsync()
        XCTAssertEqual(wireFilesAsync, ["/tmp/a.txt", "/tmp/b.png"])

        // Error propagation over wire transport.
        XCTAssertThrowsError(try client.writeText("bad\0nul")) { err in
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

    func testLiveRuntimeRouterClientRoundTripsRealApplePasteboardAcrossLibNvRuntime() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let pbName = "io.github.nativeview.test.live.\(getpid()).\(UUID().uuidString)"
        let host = AppleClipboardHost(pasteboardName: pbName)
        let reg = ClipboardHostRegistration(host)
        let rc = reg.register(
            with: rt.api.pointee.register_host_ops!,
            unregister: rt.api.pointee.unregister_host_ops
        )
        XCTAssertGreaterThanOrEqual(rc, 0)
        defer { reg.unregister() }

        final class ReplyBox {
            var status: Int32 = ModStatus.internalError.rawValue
            var bytes: [UInt8] = []
        }
        var hcb = NvHostCallbacks()
        hcb.host_ctx = UnsafeMutableRawPointer(mutating: reg.opsPointer)
        hcb.invoke = { ctx, serviceId, methodId, requestId, req, outBuf, outCap, outLen in
            guard serviceId == ClipboardDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 {
                    box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len))
                }
            }
            let st = ClipboardHostRegistration.wireToDirect(
                ctx,
                NvSurfaceToken(surface_id: 0, reload_gen: 0),
                requestId,
                methodId,
                req.ptr,
                req.len,
                done,
                Unmanaged.passUnretained(reply).toOpaque()
            )
            if st < 0 { return st }
            if reply.status < 0 { return reply.status }
            outLen?.pointee = reply.bytes.count
            if reply.bytes.count > outCap { return NV_HOST_BUFFER_TOO_SMALL.rawValue }
            if !reply.bytes.isEmpty, let outBuf {
                reply.bytes.withUnsafeBytes { raw in
                    _ = memcpy(outBuf, raw.baseAddress!, reply.bytes.count)
                }
            }
            return NV_HOST_OK.rawValue
        }
        XCTAssertEqual(rt.api.pointee.set_host_callbacks(handle, &hcb), 0)
        defer { _ = rt.api.pointee.set_host_callbacks(handle, nil) }

        let router = NvRuntimeRouterTransport(api: rt.api, handle: handle)
        defer { router.shutdown() }
        let client = ClipboardClient(transport: router)

        try client.clear()
        XCTAssertFalse(try client.hasText())

        let largeText = String(repeating: "SwiftLiveRouter🚀", count: 800)
        try client.writeText(largeText)
        XCTAssertTrue(try client.hasText())
        XCTAssertEqual(try client.readText(), largeText)
        let asyncRead = try await client.readTextAsync()
        XCTAssertEqual(asyncRead, largeText)

        XCTAssertThrowsError(try client.writeText("bad\0nul")) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }
        try client.clear()
        XCTAssertFalse(try client.hasText())
    }
}
