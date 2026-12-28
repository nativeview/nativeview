import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
#if os(macOS)
import AppKit
public typealias DragOutPlatformView = NSView
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
public typealias DragOutPlatformView = UIView
#else
public typealias DragOutPlatformView = AnyObject
#endif

@MainActor
public final class AppleDragOutHost: NSObject, DragOutProvider {
    public typealias Done<T> = @Sendable (Result<T, DirectError>) -> Void
    struct SyncState: Sendable {
        var nextSessionId: UInt32 = 1; var tombstones = NvCancelTombstones()
        var activeSessionId: UInt32?; var activeRequestId: UInt64?; var activeCompletion: Done<DragOutResult>?; var sessionLive = false
    }
    nonisolated let sync = NvLockedState(SyncState())
    let resolveView: (@MainActor () -> DragOutPlatformView?)?
    let onSessionChanged: @Sendable (DragOutSessionEvent) -> Void
    var activeAllowedOps: UInt8 = 0x07
    #if os(macOS)
    var activeDraggingSession: NSDraggingSession?; var activeFilePromises: [UUID: InMemoryFilePromiseDelegate] = [:]; var activeDragPromiseIds: [UUID] = []
    #elseif canImport(UIKit) && !os(watchOS)
    var attachedViews = NSHashTable<UIView>.weakObjects(); var pendingIosRequest: DragOutRequest?
    #endif

    nonisolated public init(resolveView: (@MainActor () -> DragOutPlatformView?)? = nil, sessionChanged: @escaping @Sendable (DragOutSessionEvent) -> Void = { _ in }) {
        self.resolveView = resolveView; self.onSessionChanged = sessionChanged; super.init()
    }
    nonisolated public static func install(resolveView: (@MainActor () -> DragOutPlatformView?)? = nil) {
        let hub = NvLocalEventHub(); let z = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        let host = AppleDragOutHost(resolveView: resolveView, sessionChanged: { _ = DragOutHostRegistration.emitSessionChanged(sink: hub.directEventSink, target: z, event: $0) })
        NvServiceRegistry.shared.registerEventTransport(hub, for: DragOutDirectConstants.serviceId); NvServiceRegistry.shared.registerProvider(host, for: DragOutDirectConstants.serviceId)
    }
    deinit { sync.withLock { s -> Done<DragOutResult>? in let c = s.activeCompletion; s.activeCompletion = nil; s.activeSessionId = nil; s.activeRequestId = nil; s.sessionLive = false; return c }?(.failure(.status(ModStatus.cancelled.rawValue))) }
    nonisolated public func capabilities(surface: NvSurfaceToken) throws -> DragOutCapabilities { DragOutCapabilities(supportsDragOut: true, supportsFiles: true, supportsImages: true, supportsCustomPreview: true, supportsMultiItem: true, requiresPointerGesture: true, reserved0: 0, reserved1: 0) }

    nonisolated public func startDrag(surface: NvSurfaceToken, requestId: UInt64, request: DragOutRequest, completion: @escaping Done<DragOutResult>) {
        if sync.withLock({ $0.tombstones.consume(requestId) }) { completion(.failure(.status(ModStatus.cancelled.rawValue))); return }
        guard !request.items.isEmpty, request.items.count <= 64, request.allowedOperations != 0, (request.allowedOperations & ~0x07) == 0, Self.validateItems(request.items) else { completion(.failure(.status(ModStatus.invalidArg.rawValue))); return }
        guard let sid: UInt32 = sync.withLock({ s in
            guard s.activeSessionId == nil else { return nil }
            let id = s.nextSessionId; s.nextSessionId = id &+ 1 == 0 ? 1 : id &+ 1
            s.activeSessionId = id; s.activeRequestId = requestId; s.activeCompletion = completion; s.sessionLive = false; return id
        }) else { completion(.failure(.status(ModStatus.invalidArg.rawValue))); return }
        Task { @MainActor [weak self] in self?.startOnMain(request: request, sessionId: sid) }
    }

    private func startOnMain(request: DragOutRequest, sessionId: UInt32) {
        guard sync.withLock({ $0.activeSessionId == sessionId }) else { return }
        activeAllowedOps = request.allowedOperations; emitSession(sessionId: sessionId, phase: .started, operation: .none, x: request.originX, y: request.originY)
        #if os(macOS)
        beginMacDrag(request: request, sessionId: sessionId)
        #elseif canImport(UIKit) && !os(watchOS)
        beginIosDrag(request: request, sessionId: sessionId)
        #else
        finishSession(operation: .none, cancelled: true, x: request.originX, y: request.originY)
        #endif
    }

    nonisolated private func abortPending(matching reqId: UInt64?) -> (UInt32, Done<DragOutResult>)? {
        let hit: (UInt32, Done<DragOutResult>)? = sync.withLock { s in
            if let reqId, s.activeRequestId != reqId { s.tombstones.insert(reqId); return nil }
            guard let sid = s.activeSessionId, !s.sessionLive, let done = s.activeCompletion else { return nil }
            s.activeSessionId = nil; s.activeRequestId = nil; s.activeCompletion = nil; return (sid, done)
        }
        if let (sid, _) = hit { Task { @MainActor [weak self] in
            #if canImport(UIKit) && !os(watchOS)
            self?.pendingIosRequest = nil
            #endif
            self?.emitSession(sessionId: sid, phase: .cancelled, operation: .none, x: 0, y: 0)
        } }
        return hit
    }
    nonisolated public func cancelDrag(surface: NvSurfaceToken) throws -> Bool {
        guard let (sid, done) = abortPending(matching: nil) else { return false }
        done(.success(DragOutResult(sessionId: sid, operation: .none, accepted: false, cancelled: true))); return true
    }
    nonisolated public func cancel(surface: NvSurfaceToken, requestId: UInt64) { abortPending(matching: requestId)?.1(.failure(.status(ModStatus.cancelled.rawValue))) }

    func finishSession(operation: DragOperation, cancelled: Bool, x: Float, y: Float) {
        guard let (sid, done): (UInt32, Done<DragOutResult>) = sync.withLock({ s in
            guard let sid = s.activeSessionId, let done = s.activeCompletion else { return nil }
            s.activeSessionId = nil; s.activeRequestId = nil; s.activeCompletion = nil; s.sessionLive = false; return (sid, done)
        }) else { return }
        #if os(macOS)
        activeDraggingSession = nil
        #elseif canImport(UIKit) && !os(watchOS)
        pendingIosRequest = nil
        #endif
        let op = cancelled ? DragOperation.none : operation
        emitSession(sessionId: sid, phase: cancelled ? .cancelled : .ended, operation: op, x: x, y: y)
        done(.success(DragOutResult(sessionId: sid, operation: op, accepted: !cancelled && op != .none, cancelled: cancelled)))
    }
    func emitSession(sessionId: UInt32, phase: DragOutPhase, operation: DragOperation, x: Float, y: Float) { onSessionChanged(DragOutSessionEvent(sessionId: sessionId, phase: phase, operation: operation, reserved0: 0, reserved1: 0, screenX: x, screenY: y)) }

    nonisolated static func validateItems(_ items: [DragOutItem]) -> Bool {
        items.allSatisfy { item in
            if let f = item.filename, !isSafeFilename(f) { return false }
            switch item.kind {
            case .text: return item.text.map { !$0.isEmpty && !$0.utf8.contains(0) } ?? false
            case .file: return item.text.flatMap(localPath(from:)) != nil
            case .uri: return item.text.map(isAllowedUri) ?? false
            case .image, .bytes: return !item.bytes.isEmpty
            }
        }
    }
    nonisolated static func hasControl(_ s: String) -> Bool { s.unicodeScalars.contains { $0.value < 0x20 || $0.value == 0x7F } }
    nonisolated static func isSafeFilename(_ n: String) -> Bool { !n.isEmpty && n != "." && n != ".." && n.utf8.count <= 255 && !n.contains("/") && !n.contains("\\") && !n.contains(":") && !hasControl(n) }
    nonisolated static func isAllowedUri(_ u: String) -> Bool {
        guard u.utf8.count <= 8192, !u.unicodeScalars.contains(where: { $0.value <= 0x20 || $0.value == 0x7F }) else { return false }
        let l = u.lowercased(); return (l.hasPrefix("https://") && u.count > 8) || (l.hasPrefix("http://") && u.count > 7) || (l.hasPrefix("mailto:") && u.count > 7)
    }
    nonisolated static func localPath(from raw: String) -> String? {
        guard !raw.isEmpty, raw.utf8.count <= 4096, !hasControl(raw) else { return nil }
        let path: String
        if raw.lowercased().hasPrefix("file:") {
            guard raw.hasPrefix("file://"), let url = URL(string: raw), url.isFileURL, url.host.map({ $0.isEmpty || $0.lowercased() == "localhost" }) ?? true else { return nil }
            path = url.path
        } else { path = raw }
        guard path.hasPrefix("/"), !hasControl(path) else { return nil }
        let bad = { (s: String) in s.split(omittingEmptySubsequences: false, whereSeparator: { $0 == "/" || $0 == "\\" }).contains("..") }
        return (!bad(raw) && !bad(path)) ? path : nil
    }
}
