import CNvAbi
import Foundation
import NativeViewHost
import NativeViewShareAppleCore
import ShareHybridAbi
import SharePolicy

private final class AppleShareCancelState: @unchecked Sendable {
    private static let maxCancelTombstones = 256
    let lock = NSLock()
    var destroyed = false
    var active: [UInt64: AppleShareCallbackBox] = [:]
    var cancelledTombstones: Set<UInt64> = []
    var cancelOrder: [UInt64] = []

    func registerOrSuppress(
        requestId: UInt64,
        completion: @escaping @Sendable (Result<ShareResult, DirectError>) -> Void
    ) -> AppleShareCallbackBox? {
        lock.lock()
        defer { lock.unlock() }
        if destroyed || cancelledTombstones.remove(requestId) != nil {
            return nil
        }
        if let superseded = active[requestId] {
            superseded.cancelled = true
        }
        let box = AppleShareCallbackBox(
            requestId: requestId,
            hostState: self,
            completion: completion
        )
        active[requestId] = box
        return box
    }

    func cancel(requestId: UInt64) {
        lock.lock()
        if let activeBox = active.removeValue(forKey: requestId) {
            activeBox.cancelled = true
            lock.unlock()
            return
        }
        if cancelledTombstones.insert(requestId).inserted {
            cancelOrder.append(requestId)
            if cancelOrder.count > Self.maxCancelTombstones {
                let evicted = cancelOrder.removeFirst()
                cancelledTombstones.remove(evicted)
            }
        }
        lock.unlock()
    }

    func markDestroyed() {
        lock.lock()
        destroyed = true
        for (_, box) in active {
            box.cancelled = true
        }
        active.removeAll()
        cancelledTombstones.removeAll()
        cancelOrder.removeAll()
        lock.unlock()
    }
}

private final class AppleShareCallbackBox: @unchecked Sendable {
    let requestId: UInt64
    let hostState: AppleShareCancelState
    let completion: @Sendable (Result<ShareResult, DirectError>) -> Void
    var cancelled = false

    init(
        requestId: UInt64,
        hostState: AppleShareCancelState,
        completion: @escaping @Sendable (Result<ShareResult, DirectError>) -> Void
    ) {
        self.requestId = requestId
        self.hostState = hostState
        self.completion = completion
    }
}

private func appleShareDoneCallback(
    ctx: UnsafeMutableRawPointer?,
    status: Int32,
    outcomeRaw: UInt8,
    activityPtr: UnsafePointer<UInt8>?,
    activityLen: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<AppleShareCallbackBox>.fromOpaque(ctx).takeRetainedValue()
    let state = box.hostState
    state.lock.lock()
    if state.active[box.requestId] === box {
        state.active.removeValue(forKey: box.requestId)
    }
    let suppressed = box.cancelled || state.destroyed
    state.lock.unlock()
    if suppressed {
        return
    }
    if status == NV_SHARE_APPLE_OK {
        let outcome = ShareOutcome(rawValue: outcomeRaw) ?? .dismissed
        var activityType: String?
        if let activityPtr, activityLen > 0 {
            let capped = min(activityLen, Int(NV_MAX_SHARE_ACTIVITY_TYPE_BYTES))
            activityType = String(
                decoding: UnsafeBufferPointer(start: activityPtr, count: capped),
                as: UTF8.self
            )
        }
        box.completion(.success(ShareResult(outcome: outcome, activityType: activityType)))
    } else {
        box.completion(.failure(.status(status)))
    }
}

/// Apple (macOS `NSSharingServicePicker` / iOS `UIActivityViewController`) Swift 6 Direct-FFI
/// Share host leaf, backed by the canonical `NativeViewShareAppleCore` C/ObjC core.
public final class AppleShareHost: HybridShareHost, @unchecked Sendable {
    private let raw: OpaquePointer
    private let cancelState = AppleShareCancelState()

    public init() {
        guard let handle = nv_share_apple_create() else {
            preconditionFailure("nv_share_apple_create returned null")
        }
        self.raw = handle
    }

    deinit {
        cancelState.markDestroyed()
        nv_share_apple_destroy(raw)
    }

    public func canShare(surface: NvSurfaceToken) throws -> Bool {
        _ = surface
        var can: UInt8 = 0
        let rc = nv_share_apple_can_share(raw, &can)
        if rc != NV_SHARE_APPLE_OK {
            throw DirectError.status(rc)
        }
        return can != 0
    }

    public func share(
        surface: NvSurfaceToken,
        requestId: UInt64,
        payload: SharePayload,
        completion: @escaping @Sendable (Result<ShareResult, DirectError>) -> Void
    ) {
        _ = surface
        guard let box = cancelState.registerOrSuppress(requestId: requestId, completion: completion) else {
            return
        }

        let titleBytes = payload.title.map { Array($0.utf8) } ?? []
        let textBytes = payload.text.map { Array($0.utf8) } ?? []
        let urlBytes = payload.url.map { Array($0.utf8) } ?? []
        let subjectBytes = payload.subject.map { Array($0.utf8) } ?? []

        if payload.filePaths.count > Int(NV_MAX_SHARE_FILE_PATHS) {
            let ctx = Unmanaged.passRetained(box).toOpaque()
            appleShareDoneCallback(
                ctx: ctx,
                status: ModStatus.invalidArg.rawValue,
                outcomeRaw: UInt8(NV_SHARE_OUTCOME_DISMISSED),
                activityPtr: nil,
                activityLen: 0
            )
            return
        }

        var flatFiles: [UInt8] = []
        var fileOffsets: [Int] = []
        var fileLens: [Int] = []
        fileOffsets.reserveCapacity(payload.filePaths.count)
        fileLens.reserveCapacity(payload.filePaths.count)
        for path in payload.filePaths {
            let bytes = Array(path.utf8)
            fileOffsets.append(flatFiles.count)
            fileLens.append(bytes.count)
            flatFiles.append(contentsOf: bytes)
        }

        let hasUrlField: Int32 = payload.url != nil ? 1 : 0
        let ctx = Unmanaged.passRetained(box).toOpaque()
        titleBytes.withUnsafeBufferPointer { titleBuf in
            textBytes.withUnsafeBufferPointer { textBuf in
                urlBytes.withUnsafeBufferPointer { urlBuf in
                    subjectBytes.withUnsafeBufferPointer { subBuf in
                        flatFiles.withUnsafeBufferPointer { flatBuf in
                            var ptrs: [UnsafePointer<UInt8>?] = []
                            ptrs.reserveCapacity(fileOffsets.count)
                            for i in 0..<fileOffsets.count {
                                if fileLens[i] > 0, let base = flatBuf.baseAddress {
                                    ptrs.append(base.advanced(by: fileOffsets[i]))
                                } else {
                                    ptrs.append(nil)
                                }
                            }
                            ptrs.withUnsafeBufferPointer { ptrsBuf in
                                fileLens.withUnsafeBufferPointer { lensBuf in
                                    let valid = nv_share_validate_raw_payload(
                                        titleBuf.isEmpty ? nil : titleBuf.baseAddress,
                                        titleBuf.count,
                                        textBuf.isEmpty ? nil : textBuf.baseAddress,
                                        textBuf.count,
                                        urlBuf.isEmpty ? nil : urlBuf.baseAddress,
                                        urlBuf.count,
                                        hasUrlField,
                                        subBuf.isEmpty ? nil : subBuf.baseAddress,
                                        subBuf.count,
                                        ptrsBuf.isEmpty ? nil : ptrsBuf.baseAddress,
                                        lensBuf.isEmpty ? nil : lensBuf.baseAddress,
                                        lensBuf.count
                                    )
                                    if valid == 0 {
                                        appleShareDoneCallback(
                                            ctx: ctx,
                                            status: ModStatus.invalidArg.rawValue,
                                            outcomeRaw: UInt8(NV_SHARE_OUTCOME_DISMISSED),
                                            activityPtr: nil,
                                            activityLen: 0
                                        )
                                        return
                                    }
                                    var cPayload = NvShareApplePayload(
                                        title: titleBuf.isEmpty ? nil : titleBuf.baseAddress,
                                        title_len: titleBuf.count,
                                        text: textBuf.isEmpty ? nil : textBuf.baseAddress,
                                        text_len: textBuf.count,
                                        url: urlBuf.isEmpty ? nil : urlBuf.baseAddress,
                                        url_len: urlBuf.count,
                                        subject: subBuf.isEmpty ? nil : subBuf.baseAddress,
                                        subject_len: subBuf.count,
                                        file_ptrs: ptrsBuf.isEmpty ? nil : ptrsBuf.baseAddress,
                                        file_lens: lensBuf.isEmpty ? nil : lensBuf.baseAddress,
                                        file_count: lensBuf.count
                                    )
                                    nv_share_apple_share(raw, &cPayload, appleShareDoneCallback, ctx)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        _ = surface
        cancelState.cancel(requestId: requestId)
    }
}
