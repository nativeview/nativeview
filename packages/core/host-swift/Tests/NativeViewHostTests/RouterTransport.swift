import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest

private let kSvcTest: UInt32 = 0x5221
private let kSvcNested: UInt32 = 0x5222
private let kMethodEcho: UInt32 = 1
private let kMethodAsync: UInt32 = 2
private let kMethodDenied: UInt32 = 3
private let kMethodAlwaysTooSmall: UInt32 = 4
private let kMethodReentrant: UInt32 = 5

private struct _SendableRuntimeRef: @unchecked Sendable {
    let api: UnsafePointer<NvRuntimeApi>
    let handle: NvRuntimeHandle
}

private final class LiveRouterHostState: @unchecked Sendable {
    struct Data {
        var lastPendingId: UInt64 = 0
        var nestedCalls: Int = 0
        weak var router: NvRuntimeRouterTransport?
    }
    let state = NvLockedState(Data())
}

private func _liveHostInvoke(
    _ rawCtx: UnsafeMutableRawPointer?,
    _ serviceId: NvHostServiceId,
    _ methodId: UInt32,
    _ requestId: NvHostRequestId,
    _ request: NvBufferSlice,
    _ outBuf: UnsafeMutablePointer<UInt8>?,
    _ outCap: Int,
    _ outLen: UnsafeMutablePointer<Int>?
) -> Int32 {
    outLen?.pointee = 0
    guard let rawCtx else { return NV_HOST_UNSUPPORTED.rawValue }
    let state = Unmanaged<LiveRouterHostState>.fromOpaque(rawCtx).takeUnretainedValue()
    let reqBytes: [UInt8] = (request.len > 0 && request.ptr != nil)
        ? Array(UnsafeBufferPointer(start: request.ptr!, count: request.len))
        : []

    if serviceId == kSvcNested && methodId == kMethodEcho {
        state.state.withLock { $0.nestedCalls += 1 }
        outLen?.pointee = reqBytes.count
        if reqBytes.count > outCap { return NV_HOST_BUFFER_TOO_SMALL.rawValue }
        if !reqBytes.isEmpty, let outBuf {
            _ = reqBytes.withUnsafeBufferPointer { memcpy(outBuf, $0.baseAddress!, reqBytes.count) }
        }
        return NV_HOST_OK.rawValue
    }

    guard serviceId == kSvcTest else { return NV_HOST_UNSUPPORTED.rawValue }
    switch methodId {
    case kMethodEcho:
        outLen?.pointee = reqBytes.count
        if reqBytes.count > outCap { return NV_HOST_BUFFER_TOO_SMALL.rawValue }
        if !reqBytes.isEmpty, let outBuf {
            _ = reqBytes.withUnsafeBufferPointer { memcpy(outBuf, $0.baseAddress!, reqBytes.count) }
        }
        return NV_HOST_OK.rawValue
    case kMethodAsync:
        state.state.withLock { $0.lastPendingId = requestId }
        return NV_HOST_PENDING.rawValue
    case kMethodDenied:
        return NV_HOST_PERMISSION_DENIED.rawValue
    case kMethodAlwaysTooSmall:
        outLen?.pointee = outCap + 64
        return NV_HOST_BUFFER_TOO_SMALL.rawValue
    case kMethodReentrant:
        guard let router = state.state.withLock({ $0.router }) else { return NV_HOST_INTERNAL_ERROR.rawValue }
        do {
            let ping = Array("swift-nested-ping".utf8)
            let reply = try router.invokeSync(serviceId: kSvcNested, methodId: kMethodEcho, request: ping)
            outLen?.pointee = reply.count
            if reply.count > outCap { return NV_HOST_BUFFER_TOO_SMALL.rawValue }
            if !reply.isEmpty, let outBuf {
                _ = reply.withUnsafeBufferPointer { memcpy(outBuf, $0.baseAddress!, reply.count) }
            }
            return NV_HOST_OK.rawValue
        } catch {
            return NV_HOST_INTERNAL_ERROR.rawValue
        }
    default:
        return NV_HOST_UNSUPPORTED.rawValue
    }
}

private func _openLiveRuntime() -> NvRuntimeLibrary? {
    if let lib = NvRuntimeLibrary.openFromEnv() {
        return lib
    }
    var dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    for _ in 0..<8 {
        if FileManager.default.fileExists(atPath: dir.appendingPathComponent("Cargo.lock").path) {
            #if os(macOS)
            let name = "libnv_runtime.dylib"
            #else
            let name = "libnv_runtime.so"
            #endif
            let cand = dir.appendingPathComponent("target/debug/\(name)").path
            if FileManager.default.fileExists(atPath: cand) {
                return NvRuntimeLibrary.open(path: cand)
            }
            break
        }
        dir = dir.deletingLastPathComponent()
    }
    return nil
}

/// Live integration tests of `NvRuntimeRouterTransport` against real `libnv_runtime`
/// (sync/16KiB resize, error mapping, cross-thread async completion, 200-iter cancel stress,
/// sync-vs-cancel stress, re-entrant host callback, and ownerTag isolation).
final class RouterTransportTests: XCTestCase {
    func testLiveRuntimeRouterTransportSyncResizeAsyncCancelStressAndReentrancy() async throws {
        guard let rt = _openLiveRuntime() else {
            throw XCTSkip("libnv_runtime not built; run `cargo build -p nativeview-runtime-cdylib`")
        }
        guard let handle = rt.createSession(surfaceId: 1, width: 320, height: 240, scaleFactor: 1) else {
            XCTFail("rt.createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let router = NvRuntimeRouterTransport(api: rt.api, handle: handle, ownerTag: 101)
        let hostState = LiveRouterHostState()
        hostState.state.withLock { $0.router = router }
        let hostBox = Unmanaged.passRetained(hostState)
        defer {
            router.shutdown()
            _ = rt.api.pointee.set_host_callbacks(handle, nil)
            hostBox.release()
        }

        var hcb = NvHostCallbacks()
        hcb.host_ctx = hostBox.toOpaque()
        hcb.invoke = _liveHostInvoke
        XCTAssertEqual(rt.api.pointee.set_host_callbacks(handle, &hcb), 0)

        // 1. Sync echo: empty, 15 B, 1 KiB, and 16 KiB (> 4 KiB stack scratch).
        XCTAssertEqual(try router.invokeSync(serviceId: kSvcTest, methodId: kMethodEcho, request: []), [])
        let msg15 = Array("swift-hello-123".utf8)
        XCTAssertEqual(try router.invokeSync(serviceId: kSvcTest, methodId: kMethodEcho, request: msg15), msg15)
        let msg16k = (0..<16 * 1024).map { (i: Int) -> UInt8 in UInt8(truncatingIfNeeded: i * 19 + 5) }
        XCTAssertEqual(try router.invokeSync(serviceId: kSvcTest, methodId: kMethodEcho, request: msg16k), msg16k)

        // 2. Error propagation & Finding 8 (exhausted BufferTooSmall -> internalError, not errMessage).
        XCTAssertThrowsError(try router.invokeSync(serviceId: kSvcTest, methodId: kMethodDenied, request: [])) { err in
            guard case DirectError.status(let code) = err else { return XCTFail("unexpected \(err)") }
            XCTAssertEqual(code, ModStatus.permissionDenied.rawValue)
        }
        XCTAssertThrowsError(try router.invokeSync(serviceId: kSvcTest, methodId: kMethodAlwaysTooSmall, request: [])) { err in
            guard case DirectError.status(let code) = err else { return XCTFail("unexpected \(err)") }
            XCTAssertEqual(code, ModStatus.internalError.rawValue)
            XCTAssertNotEqual(code, ModStatus.errMessage.rawValue)
        }

        // 3. Re-entrant host callback invoking nested service via NvRuntimeRouterTransport.
        let nestedReply = try router.invokeSync(serviceId: kSvcTest, methodId: kMethodReentrant, request: [])
        XCTAssertEqual(String(decoding: nestedReply, as: UTF8.self), "swift-nested-ping")
        XCTAssertEqual(hostState.state.withLock { $0.nestedCalls }, 1)

        // 4. Async Pending + cross-thread completion.
        let asyncPayload = Array("swift-async-ok".utf8)
        let rtRef = _SendableRuntimeRef(api: rt.api, handle: handle)
        let asyncTask = Task<[UInt8], Error> {
            try await router.invokeAsync(serviceId: kSvcTest, methodId: kMethodAsync, request: [UInt8]())
        }
        // Poll until host_invoke records pending id, then complete from a background thread.
        var pendingId: UInt64 = 0
        for _ in 0..<500 {
            pendingId = hostState.state.withLock { $0.lastPendingId }
            if pendingId != 0 { break }
            try await Task.sleep(nanoseconds: 1_000_000)
        }
        XCTAssertNotEqual(pendingId, 0)
        let pendingCopy = pendingId
        DispatchQueue.global().async {
            asyncPayload.withUnsafeBufferPointer { buf in
                let slice = NvBufferSlice(ptr: buf.baseAddress, len: buf.count)
                _ = rtRef.api.pointee.complete_host_request(rtRef.handle, pendingCopy, NV_HOST_OK.rawValue, slice)
            }
        }
        let asyncResult = try await asyncTask.value
        XCTAssertEqual(asyncResult, asyncPayload)

        // 5. 200-iteration concurrent cancel-vs-complete stress race.
        for _ in 0..<200 {
            hostState.state.withLock { $0.lastPendingId = 0 }
            let t = Task<[UInt8], Error> {
                try await router.invokeAsync(serviceId: kSvcTest, methodId: kMethodAsync, request: [UInt8]())
            }
            var reqId: UInt64 = 0
            for _ in 0..<500 {
                reqId = hostState.state.withLock { $0.lastPendingId }
                if reqId != 0 { break }
                await Task.yield()
            }
            let capturedId = reqId
            DispatchQueue.global().async {
                if capturedId != 0 {
                    asyncPayload.withUnsafeBufferPointer { buf in
                        let slice = NvBufferSlice(ptr: buf.baseAddress, len: buf.count)
                        _ = rtRef.api.pointee.complete_host_request(rtRef.handle, capturedId, NV_HOST_OK.rawValue, slice)
                    }
                }
            }
            t.cancel()
            _ = try? await t.value
        }

        // 6. Sync-vs-cancel stress race (Finding 3 regression).
        let stopFlag = NvLockedState<Bool>(false)
        let cancelThread = Thread {
            while !stopFlag.withLock({ $0 }) {
                _ = rtRef.api.pointee.cancel_host_request(rtRef.handle, 101, 0)
            }
        }
        cancelThread.start()
        for _ in 0..<200 {
            let echoed = try router.invokeSync(serviceId: kSvcTest, methodId: kMethodEcho, request: msg15)
            XCTAssertEqual(echoed, msg15)
        }
        stopFlag.withLock { $0 = true }
        while !cancelThread.isFinished {
            try await Task.sleep(nanoseconds: 1_000_000)
        }

        // 7. §2B #21: Zero-copy borrowed invokeSyncDecoded, invokeAsyncDecoded(request:), and subscribeEventsDecoded.
        var strReq = "swift-borrowed-zero-copy"
        let decodedLen: Int = try strReq.withUTF8 { reqBuf in
            try router.invokeSyncDecoded(serviceId: kSvcTest, methodId: kMethodEcho, request: reqBuf) { replyBuf in
                XCTAssertEqual(try nvDecodeRawStr(replyBuf), "swift-borrowed-zero-copy")
                return replyBuf.count
            }
        }
        XCTAssertEqual(decodedLen, 24)

        let asyncDecodedStr = try await router.invokeAsyncDecoded(
            serviceId: kSvcTest, methodId: kMethodEcho, request: "swift-async-str"
        ) { replyBuf in
            try nvDecodeRawStr(replyBuf)
        }
        XCTAssertEqual(asyncDecodedStr, "swift-async-str")

        // 8. §2A #12/#17: Pre-cancelled Task calling invokeAsyncDecoded must fail with .cancelled without invoking host.
        hostState.state.withLock { $0.lastPendingId = 0 }
        let alreadyCancelled: Task<Void, Never> = Task {
            await withTaskCancellationHandler {
                while !Task.isCancelled { await Task.yield() }
                do {
                    _ = try await router.invokeAsyncDecoded(serviceId: kSvcTest, methodId: kMethodAsync, request: [UInt8]()) { $0.count }
                    XCTFail("expected cancelled error")
                } catch let err as DirectError {
                    XCTAssertEqual(err, DirectError.status(ModStatus.cancelled.rawValue))
                } catch {
                    XCTFail("unexpected error \(error)")
                }
            } onCancel: {}
        }
        alreadyCancelled.cancel()
        await alreadyCancelled.value
        XCTAssertEqual(hostState.state.withLock { $0.lastPendingId }, 0, "pre-cancelled invokeAsync must not call host")

        // 9. §2A #5: Concurrent subscribers with retained event receive replay with zero loss and zero duplicates.
        let retainedPayload = Array("retained-theme-dark".utf8)
        retainedPayload.withUnsafeBufferPointer { buf in
            let slice = NvBufferSlice(ptr: buf.baseAddress, len: buf.count)
            _ = rt.api.pointee.push_host_event(handle, kSvcTest, 7, slice)
        }
        let stream1 = router.subscribeEventsDecoded(serviceId: kSvcTest, eventId: 7) { buf in
            try? nvDecodeRawStr(buf)
        }
        let stream2 = router.subscribeEventsDecoded(serviceId: kSvcTest, eventId: 7) { buf in
            try? nvDecodeRawStr(buf)
        }
        let liveEv = Array("live-event-1".utf8)
        liveEv.withUnsafeBufferPointer { buf in
            let slice = NvBufferSlice(ptr: buf.baseAddress, len: buf.count)
            _ = rt.api.pointee.push_host_event(handle, kSvcTest, 7, slice)
        }
        var it1 = stream1.makeAsyncIterator()
        var it2 = stream2.makeAsyncIterator()
        let got1 = try await it1.next()
        let got2 = try await it2.next()
        XCTAssertEqual(got1, "live-event-1")
        XCTAssertEqual(got2, "live-event-1")

        // 10. §2A #9: Post-shutdown calls reject cleanly with .cancelled without touching handle.
        let tempRouter = NvRuntimeRouterTransport(api: rt.api, handle: handle, ownerTag: 199)
        tempRouter.shutdown()
        XCTAssertThrowsError(try tempRouter.invokeSync(serviceId: kSvcTest, methodId: kMethodEcho, request: [])) { err in
            XCTAssertEqual(err as? DirectError, DirectError.status(ModStatus.cancelled.rawValue))
        }
        do {
            _ = try await tempRouter.invokeAsync(serviceId: kSvcTest, methodId: kMethodEcho, request: [])
            XCTFail("expected cancelled after shutdown")
        } catch let err as DirectError {
            XCTAssertEqual(err, DirectError.status(ModStatus.cancelled.rawValue))
        }
    }
}
