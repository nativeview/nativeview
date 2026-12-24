import Foundation
import NativeViewHost

/// `NvServiceTransport` conformance for `AppleUrlSessionEngine`, allowing generated `HttpClient`
/// instances (`HttpClient(transport: engine)`) to invoke all 22 methods and subscribe to all 6
/// `#[event]` push streams directly over the native Apple `URLSession` leaf.
extension AppleUrlSessionEngine: NvServiceTransport {
    public func verifySchema(serviceId: UInt32, schemaHash: UInt64, serviceName: String) throws {
        _ = serviceName
        guard serviceId == HttpDirectConstants.serviceId,
              schemaHash == HttpDirectConstants.schemaHash
        else {
            throw DirectError.status(ModStatus.schemaMismatch.rawValue)
        }
    }

    public func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        eventHub.events(serviceId: serviceId)
    }

    public func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == HttpDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        switch methodId {
        case HttpDirectConstants.methodCapabilities:
            guard request.isEmpty else { throw DirectError.status(ModStatus.codec.rawValue) }
            let caps = try capabilities()
            return try encodeWirePayload { try caps.encodeWire(into: &$0) }

        case HttpDirectConstants.methodCreateSession:
            let cfg: HttpSessionConfig = try decodeWirePayload(request) { try HttpSessionConfig.decodeWire(from: &$0) }
            let sid = try createSession(config: cfg)
            return try encodeWirePayload { $0.putU64(sid) }

        case HttpDirectConstants.methodCloseSession:
            let sid: UInt64 = try decodeWirePayload(request) { try $0.readU64() }
            try closeSession(sessionId: sid)
            return []

        case HttpDirectConstants.methodOpenStream:
            let (sid, req, credits): (UInt64, HttpRequest, UInt32) = try decodeWirePayload(request) { r in
                let s = try r.readU64()
                let rq = try HttpRequest.decodeWire(from: &r)
                let cr = try r.readU32()
                return (s, rq, cr)
            }
            let streamId = try openStream(sessionId: sid, req: req, initialReadCredits: credits)
            return try encodeWirePayload { $0.putU64(streamId) }

        case HttpDirectConstants.methodGrantReadCredits:
            let (streamId, extra): (UInt64, UInt32) = try decodeWirePayload(request) { r in
                (try r.readU64(), try r.readU32())
            }
            try grantReadCredits(streamId: streamId, additionalBytes: extra)
            return []

        case HttpDirectConstants.methodCancelStream:
            let streamId: UInt64 = try decodeWirePayload(request) { try $0.readU64() }
            try cancelStream(streamId: streamId)
            return []

        case HttpDirectConstants.methodSendBeacon:
            let (sid, req): (UInt64, HttpRequest) = try decodeWirePayload(request) { r in
                (try r.readU64(), try HttpRequest.decodeWire(from: &r))
            }
            let accepted = try sendBeacon(sessionId: sid, req: req)
            return try encodeWirePayload { $0.putBool(accepted) }

        case HttpDirectConstants.methodStartDownload:
            let (sid, req): (UInt64, DownloadRequest) = try decodeWirePayload(request) { r in
                (try r.readU64(), try DownloadRequest.decodeWire(from: &r))
            }
            let tid = try startDownload(sessionId: sid, req: req)
            return Array(tid.utf8)

        case HttpDirectConstants.methodStartUpload:
            let (sid, req): (UInt64, UploadRequest) = try decodeWirePayload(request) { r in
                (try r.readU64(), try UploadRequest.decodeWire(from: &r))
            }
            let tid = try startUpload(sessionId: sid, req: req)
            return Array(tid.utf8)

        case HttpDirectConstants.methodResumeTransfer:
            let (sid, req): (UInt64, ResumeTransferRequest) = try decodeWirePayload(request) { r in
                (try r.readU64(), try ResumeTransferRequest.decodeWire(from: &r))
            }
            let tid = try resumeTransfer(sessionId: sid, req: req)
            return Array(tid.utf8)

        case HttpDirectConstants.methodCancelTransfer:
            let tid = try decodeRawUtf8(request)
            try cancelTransfer(transferId: tid)
            return []

        case HttpDirectConstants.methodListTransfers:
            let sid: UInt64 = try decodeWirePayload(request) { try $0.readU64() }
            let list = try listTransfers(sessionId: sid)
            return try encodeWirePayload { w in
                try w.putLen(list.count)
                for item in list {
                    try item.encodeWire(into: &w)
                }
            }

        case HttpDirectConstants.methodAckBackgroundSession:
            let bgId = try decodeRawUtf8(request)
            try ackBackgroundSession(backgroundSessionId: bgId)
            return []

        case HttpDirectConstants.methodClearCache:
            let sid: UInt64 = try decodeWirePayload(request) { try $0.readU64() }
            try clearCache(sessionId: sid)
            return []

        case HttpDirectConstants.methodGetCookies:
            let (sid, url): (UInt64, String) = try decodeWirePayload(request) { r in
                (try r.readU64(), try r.readStr())
            }
            let cookies = try getCookies(sessionId: sid, url: url)
            return try encodeWirePayload { w in
                try w.putLen(cookies.count)
                for c in cookies {
                    try c.encodeWire(into: &w)
                }
            }

        case HttpDirectConstants.methodSetCookie:
            let (sid, url, cookie): (UInt64, String, HttpCookie) = try decodeWirePayload(request) { r in
                (try r.readU64(), try r.readStr(), try HttpCookie.decodeWire(from: &r))
            }
            try setCookie(sessionId: sid, url: url, cookie: cookie)
            return []

        case HttpDirectConstants.methodClearCookies:
            let sid: UInt64 = try decodeWirePayload(request) { try $0.readU64() }
            try clearCookies(sessionId: sid)
            return []

        case HttpDirectConstants.methodRespondAuthChallenge:
            let (cid, decision): (UInt64, AuthChallengeDecision) = try decodeWirePayload(request) { r in
                (try r.readU64(), try AuthChallengeDecision.decodeWire(from: &r))
            }
            try respondAuthChallenge(challengeId: cid, decision: decision)
            return []

        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    public func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        guard serviceId == HttpDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        switch methodId {
        case HttpDirectConstants.methodSend:
            let req: HttpRequest = try decodeWirePayload(request) { try HttpRequest.decodeWire(from: &$0) }
            let resp = try await invokeSendAsync(sessionId: req.sessionId, req: req)
            return try encodeWirePayload { try resp.encodeWire(into: &$0) }

        case HttpDirectConstants.methodSendWithSession:
            let (sid, req): (UInt64, HttpRequest) = try decodeWirePayload(request) { r in
                (try r.readU64(), try HttpRequest.decodeWire(from: &r))
            }
            let resp = try await invokeSendAsync(sessionId: sid, req: req)
            return try encodeWirePayload { try resp.encodeWire(into: &$0) }

        case HttpDirectConstants.methodWriteStreamChunk:
            let (streamId, data, eof): (UInt64, [UInt8], Bool) = try decodeWirePayload(request) { r in
                (try r.readU64(), try r.readBytes(), try r.readBool())
            }
            try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
                writeStreamChunk(requestId: 0, streamId: streamId, data: data, eof: eof) { res in
                    cont.resume(with: res)
                }
            }
            return []

        case HttpDirectConstants.methodPauseTransfer:
            let tid = try decodeRawUtf8(request)
            let token: [UInt8]? = try await withCheckedThrowingContinuation { cont in
                pauseTransfer(requestId: 0, transferId: tid) { res in
                    cont.resume(with: res)
                }
            }
            if let token {
                var out: [UInt8] = []
                out.reserveCapacity(1 + token.count)
                out.append(1)
                out.append(contentsOf: token)
                return out
            }
            return [0]

        default:
            return try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
        }
    }

    // MARK: - Private Async + Wire Helpers

    private func invokeSendAsync(sessionId: UInt64, req: HttpRequest) async throws -> HttpResponse {
        let cancelId = UInt64.random(in: 1...UInt64.max)
        let cancelFlag = NvLockedState(false)
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (cont: CheckedContinuation<HttpResponse, Error>) in
                if Task.isCancelled || cancelFlag.withLock({ $0 }) {
                    cont.resume(throwing: DirectError.status(ModStatus.cancelled.rawValue))
                    return
                }
                sendWithSession(requestId: cancelId, sessionId: sessionId, req: req) { res in
                    cont.resume(with: res)
                }
                if cancelFlag.withLock({ $0 }) {
                    cancelRequest(requestId: cancelId)
                }
            }
        } onCancel: {
            cancelFlag.withLock { $0 = true }
            cancelRequest(requestId: cancelId)
        }
    }

    private func decodeWirePayload<T>(_ bytes: [UInt8], _ body: (inout WireReader) throws -> T) throws -> T {
        var reader = WireReader(bytes)
        do {
            let value = try body(&reader)
            try reader.requireEnd()
            return value
        } catch {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
    }

    private func encodeWirePayload(_ body: (inout WireWriter) throws -> Void) throws -> [UInt8] {
        var writer = WireWriter()
        do {
            try body(&writer)
            return writer.bytes
        } catch {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
    }

    private func decodeRawUtf8(_ bytes: [UInt8]) throws -> String {
        do {
            return try nvDecodeRawStr(bytes)
        } catch {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
    }
}
