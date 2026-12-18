import CNvAbi
import Foundation
import NativeViewAiApple
import NativeViewHost
import NativeViewHostAbi
import XCTest

private final class MemoryAiProvider: AiProvider, @unchecked Sendable {
    private struct State: Sendable {
        var deferGenerate = false
        var lastCancelled: UInt64 = 0
        var pending: [UInt64: @Sendable (Result<AiGenerationResponse, DirectError>) -> Void] = [:]
    }

    private let state = NvLockedState(State())

    func setDeferGenerate(_ value: Bool) {
        state.withLock { $0.deferGenerate = value }
    }

    var lastCancelled: UInt64 {
        state.withLock { $0.lastCancelled }
    }

    func availability(surface: NvSurfaceToken) throws -> AiAvailability {
        .available
    }

    func capabilities(surface: NvSurfaceToken) throws -> AiCapabilities {
        AiCapabilities(
            onDevice: true,
            supportsRemote: false,
            supportsTextGeneration: true,
            supportsSmartReply: true,
            supportsStreaming: false,
            backendName: "swift-memory-ai"
        )
    }

    func generateText(
        surface: NvSurfaceToken,
        requestId: UInt64,
        request: AiGenerationRequest,
        completion: @escaping @Sendable (Result<AiGenerationResponse, DirectError>) -> Void
    ) {
        if request.locality == .remoteOnly {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }
        let deferred = state.withLock { s -> Bool in
            if s.deferGenerate {
                s.pending[requestId] = completion
                return true
            }
            return false
        }
        if deferred { return }
        let last = request.messages.last?.content ?? "empty"
        completion(.success(AiGenerationResponse(
            text: "echo:\(last)",
            model: "swift-memory-ai",
            finishReason: "stop"
        )))
    }

    func suggestReplies(
        surface: NvSurfaceToken,
        requestId: UInt64,
        request: SmartReplyRequest,
        completion: @escaping @Sendable (Result<[SmartReplySuggestion], DirectError>) -> Void
    ) {
        if request.entries.isEmpty {
            completion(.success([]))
            return
        }
        let limit = max(1, Int(request.maxSuggestions == 0 ? 3 : request.maxSuggestions))
        let all = [
            SmartReplySuggestion(text: "Sounds good!", confidence: 0.9),
            SmartReplySuggestion(text: "Let me check.", confidence: 0.8),
        ]
        completion(.success(Array(all.prefix(limit))))
    }

    func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        let cb: (@Sendable (Result<AiGenerationResponse, DirectError>) -> Void)? = state.withLock { s in
            s.lastCancelled = requestId
            return s.pending.removeValue(forKey: requestId)
        }
        cb?(.failure(.status(ModStatus.cancelled.rawValue)))
    }
}

final class AiClientTests: XCTestCase {
    override func tearDown() {
        NvServiceRegistry.shared.clear()
        super.tearDown()
    }

    func testInProcessDefaultRegistryAndTaskCancellation() async throws {
        NvServiceRegistry.shared.clear()

        // Real AppleAiHost reports availability & capabilities cleanly on macOS.
        let appleClient = AiClient(provider: AppleAiHost())
        let appleCaps = try appleClient.capabilities()
        XCTAssertEqual(appleCaps.backendName, "apple-foundation-models")
        _ = try appleClient.availability()

        // Default registry with MemoryAiProvider for deterministic generate + cancel tests.
        let provider = MemoryAiProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: AiDirectConstants.serviceId)
        let client = AiClient()

        XCTAssertEqual(try client.availability(), .available)
        XCTAssertEqual(try client.capabilities().backendName, "swift-memory-ai")

        let req = AiGenerationRequest(
            systemPrompt: "Be concise",
            messages: [AiMessage(role: .user, content: "Hello")],
            maxTokens: 64,
            temperature: 0.2,
            locality: .localOnly
        )
        let gen = try await client.generateText(req)
        XCTAssertEqual(gen.text, "echo:Hello")

        let replies = try await client.suggestReplies(
            SmartReplyRequest(
                entries: [SmartReplyEntry(senderId: "sam", senderName: "Sam", text: "Lunch?", isSelf: false, sentAtUnixMs: 1)],
                maxSuggestions: 2,
                toneHint: "casual"
            )
        )
        XCTAssertEqual(replies.map(\.text), ["Sounds good!", "Let me check."])

        // Task cancellation routes to provider.cancel.
        provider.setDeferGenerate(true)
        let pendingTask = Task { try await client.generateText(req) }
        try await Task.sleep(nanoseconds: 25_000_000)
        pendingTask.cancel()
        do {
            _ = try await pendingTask.value
            XCTFail("expected cancellation error")
        } catch let err as DirectError {
            guard case .status(let code) = err else {
                XCTFail("expected status error, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.cancelled.rawValue)
        }
        XCTAssertNotEqual(provider.lastCancelled, 0)
    }

    func testLiveRuntimeRouterTransport() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let provider = MemoryAiProvider()
        let reg = AiHostRegistration(provider)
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
            guard serviceId == AiDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 {
                    box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len))
                }
            }
            let st = AiHostRegistration.wireToDirect(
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
        let client = AiClient(transport: router)

        XCTAssertEqual(try client.availability(), .available)
        XCTAssertEqual(try client.capabilities().backendName, "swift-memory-ai")
        let gen = try await client.generateText(
            AiGenerationRequest(messages: [AiMessage(role: .user, content: "LiveSwift")])
        )
        XCTAssertEqual(gen.text, "echo:LiveSwift")
    }
}
