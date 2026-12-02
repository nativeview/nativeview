import CNveAbi
import Foundation
import NveHost
import NveHostAbi
import NveLinkingAppleCore

/// Validates a deep link per `nve_linking::contract` via `NveLinkingAppleCore`, returning the
/// trimmed URL or `nil`.
func validateLinkingUrl(_ raw: String) -> String? {
    let bytes = Array(raw.utf8)
    var start: Int = 0
    var len: Int = 0
    let ok = bytes.withUnsafeBufferPointer { buf in
        nve_linking_apple_validate_url(
            buf.baseAddress,
            buf.count,
            NveDeepLinkPolicy.maxUrlBytes,
            &start,
            &len
        )
    }
    guard ok != 0 else { return nil }
    return String(decoding: bytes[start..<(start + len)], as: UTF8.self)
}

/// Thread-safe bounded FIFO of validated deep links backed by `NveLinkingAppleCore`
/// (`nve_linking_apple_queue_*`, single source of truth shared across Apple hosts).
final class PendingUrlQueue: @unchecked Sendable {
    private let raw: OpaquePointer

    init() {
        guard let q = nve_linking_apple_queue_create(
            NveDeepLinkPolicy.maxPendingUrls,
            NveDeepLinkPolicy.maxUrlBytes
        ) else {
            preconditionFailure("nve_linking_apple_queue_create allocation failed")
        }
        self.raw = q
    }

    deinit {
        nve_linking_apple_queue_destroy(raw)
    }

    var count: Int {
        nve_linking_apple_queue_len(raw)
    }

    @discardableResult
    func enqueue(_ url: String, target: UInt32) -> Bool {
        let bytes = Array(url.utf8)
        return bytes.withUnsafeBufferPointer { buf in
            nve_linking_apple_queue_enqueue(raw, target, buf.baseAddress, buf.count, 0) != 0
        }
    }

    @discardableResult
    func enqueueLaunch(_ url: String, target: UInt32) -> Bool {
        let bytes = Array(url.utf8)
        return bytes.withUnsafeBufferPointer { buf in
            nve_linking_apple_queue_enqueue(raw, target, buf.baseAddress, buf.count, 1) != 0
        }
    }

    func take(surface: UInt32) -> String? {
        final class Box { var value: String? }
        let box = Box()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let got = nve_linking_apple_queue_take(raw, surface, { ctx, ptr, len in
            guard let ctx, let ptr else { return }
            let out = Unmanaged<Box>.fromOpaque(ctx).takeUnretainedValue()
            out.value = String(decoding: UnsafeBufferPointer(start: ptr, count: len), as: UTF8.self)
        }, ctx)
        return got != 0 ? box.value : nil
    }

    func discard(surface: UInt32) {
        nve_linking_apple_queue_discard_surface(raw, surface)
    }
}

/// Native Apple Direct-FFI linking leaf (`NSWorkspace` / `UIApplication`) backed by
/// `NveLinkingAppleCore`. The host forwards every inbound deep link (SwiftUI `.onOpenURL`,
/// `AppDelegate` / `SceneDelegate` callbacks) to `handleIncomingUrl`.
public final class AppleLinkingHost: HybridLinkingHost, @unchecked Sendable {
    private let sinkLock = NSLock()
    private let pending = PendingUrlQueue()
    private var eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)

    public init() {}

    public func openUrl(surface _: NveSurfaceToken, url: String) throws {
        let bytes = Array(url.utf8)
        let st = bytes.withUnsafeBufferPointer { buf in
            nve_linking_apple_open_url(buf.baseAddress, buf.count)
        }
        if st != NVE_LINKING_APPLE_OK {
            throw DirectError.status(st)
        }
    }

    public func canOpenUrl(surface _: NveSurfaceToken, url: String) throws -> Bool {
        let bytes = Array(url.utf8)
        var can: UInt8 = 0
        let st = bytes.withUnsafeBufferPointer { buf in
            nve_linking_apple_can_open_url(buf.baseAddress, buf.count, &can)
        }
        if st != NVE_LINKING_APPLE_OK {
            throw DirectError.status(st)
        }
        return can != 0
    }

    public func takePendingUrl(surface: NveSurfaceToken) throws -> String? {
        pending.take(surface: surface.surface_id)
    }

    public func onSurfaceTeardown(surface: NveSurfaceToken) {
        pending.discard(surface: surface.surface_id)
    }

    /// Queues `url` for `target.surface_id` (`0` = broadcast), then wakes every surface with the
    /// payload-free `url_received`. Returns `invalidArg` (nothing queued) for a rejected URL.
    @discardableResult
    public func handleIncomingUrl(
        _ url: String,
        target: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        guard pending.enqueue(url, target: target.surface_id) else {
            return ModStatus.invalidArg.rawValue
        }
        sinkLock.lock()
        let sink = eventSink
        sinkLock.unlock()
        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        return LinkingHostRegistration.emitUrlReceived(
            sink: sink,
            target: NveSurfaceToken(surface_id: 0, reload_gen: 0)
        )
    }

    /// Drops a destroyed surface's (e.g. a closed window's) targeted deep links.
    public func discardSurface(_ surfaceId: UInt32) {
        pending.discard(surface: surfaceId)
    }

    /// Attaches (or, with a null sink, detaches) the runtime's `url_received` event sink.
    public func setEventSink(_ sink: NveDirectEventSink) {
        sinkLock.lock()
        eventSink = sink
        sinkLock.unlock()
    }
}
