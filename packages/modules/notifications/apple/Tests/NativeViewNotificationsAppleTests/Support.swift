import CNvAbi
import Foundation
import NativeViewHost
@testable import NativeViewNotificationsApple
import NativeViewNotificationsAppleCore
import NotificationsHybridAbi
import NotificationsPolicy
import XCTest

/// Owns C copies of test strings for the lifetime of one synthetic core callback.
final class CStrings {
    private var buffers: [UnsafeMutableBufferPointer<UInt8>] = []

    func slice(_ s: String?) -> NvNotificationsAppleStr {
        guard let s else { return NvNotificationsAppleStr(ptr: nil, len: 0) }
        let bytes = Array(s.utf8)
        let buf = UnsafeMutableBufferPointer<UInt8>.allocate(capacity: max(1, bytes.count))
        _ = buf.initialize(from: bytes)
        buffers.append(buf)
        return NvNotificationsAppleStr(ptr: UnsafePointer(buf.baseAddress), len: bytes.count)
    }

    deinit {
        buffers.forEach { $0.deallocate() }
    }
}

extension AppleNotificationsHost {
    /// Drives the exact core → host ingress path with a synthetic `NvNotificationsAppleEvent`.
    func pushEventForTesting(
        kindRaw: UInt8,
        id: String,
        actionIndexRaw: UInt32 = NV_NOTIFICATIONS_NO_ACTION_INDEX,
        actionId: String? = nil,
        reply: String? = nil,
        url: String? = nil,
        data: [(String, String)] = [],
        isRemote: Bool = false,
        foreground: Bool = false
    ) {
        let strings = CStrings()
        let entries = data.map { NvNotificationsAppleDataEntry(key: strings.slice($0.0), value: strings.slice($0.1)) }
        entries.withUnsafeBufferPointer { buf in
            ingestEventForTesting(NvNotificationsAppleEvent(
                id: strings.slice(id),
                action_id: strings.slice(actionId),
                reply_text: strings.slice(reply),
                url: strings.slice(url),
                data: buf.baseAddress,
                data_count: buf.count,
                action_index: actionIndexRaw,
                kind: kindRaw,
                is_remote: isRemote ? 1 : 0,
                foreground: foreground ? 1 : 0
            ))
        }
    }
}

/// Decodes every notifications push event a Direct-FFI sink receives.
final class SinkCapture: @unchecked Sendable {
    let lock = NSLock()
    var clicked: [NotificationEventRecord] = []
    var dismissedIds: [String] = []
    var pushes: [PushMessageRecord] = []
    var tokens: [PushRegistration] = []
    var liveTokens: [(id: String, tokenHex: String)] = []
    var livePushToStartTokens: [String] = []

    func snapshot<T>(_ body: (SinkCapture) -> T) -> T {
        lock.withLock { body(self) }
    }
}

/// Builds a sink bound to `capture` (retained by the caller for the sink's lifetime).
func makeSink(_ capture: SinkCapture) -> NvDirectEventSink {
    let emit: @convention(c) (
        UnsafeMutableRawPointer?, NvSurfaceToken, UInt32, UInt32, UInt32, UnsafePointer<UInt8>?, Int
    ) -> Int32 = { ctx, _, svc, evId, _, ptr, len in
        guard let ctx, svc == NotificationsDirectConstants.serviceId else { return ModStatus.invalidArg.rawValue }
        let c = Unmanaged<SinkCapture>.fromOpaque(ctx).takeUnretainedValue()
        let bytes = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
        var reader = WireReader(bytes)
        c.lock.lock()
        defer { c.lock.unlock() }
        switch evId {
        case NotificationsDirectConstants.event_clicked:
            if let ev = try? NotificationsClickedEvent.decodeWire(from: &reader) { c.clicked.append(ev.event) }
        case NotificationsDirectConstants.event_dismissed:
            c.dismissedIds.append(String(decoding: bytes, as: UTF8.self))
        case NotificationsDirectConstants.event_pushReceived:
            if let ev = try? NotificationsPushReceivedEvent.decodeWire(from: &reader) { c.pushes.append(ev.message) }
        case NotificationsDirectConstants.event_pushTokenChanged:
            if let ev = try? NotificationsPushTokenChangedEvent.decodeWire(from: &reader) { c.tokens.append(ev.registration) }
        case NotificationsDirectConstants.event_livePushToken:
            if let ev = try? NotificationsLivePushTokenEvent.decodeWire(from: &reader) {
                c.liveTokens.append((id: ev.id, tokenHex: ev.tokenHex))
            }
        case NotificationsDirectConstants.event_livePushToStartToken:
            c.livePushToStartTokens.append(String(decoding: bytes, as: UTF8.self))
        default:
            return ModStatus.invalidArg.rawValue
        }
        return ModStatus.ok.rawValue
    }
    return NvDirectEventSink(sink_ctx: Unmanaged.passUnretained(capture).toOpaque(), emit_fn: emit)
}

let testSurface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

func assertStatus(_ expected: ModStatus, file: StaticString = #filePath, line: UInt = #line, _ block: () throws -> Void) {
    XCTAssertThrowsError(try block(), file: file, line: line) { err in
        guard case DirectError.status(let code) = err else {
            XCTFail("Expected DirectError.status, got \(err)", file: file, line: line)
            return
        }
        XCTAssertEqual(code, expected.rawValue, file: file, line: line)
    }
}
