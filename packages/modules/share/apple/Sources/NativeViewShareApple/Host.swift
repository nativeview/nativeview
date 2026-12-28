import CNvAbi
import Foundation
import NativeViewHost
import NativeViewShareAppleCore
import ShareHybridAbi
import SharePolicy

private final class AppleShareCallbackBox {
    let request: NvCancellableRequestBox<ShareResult>
    var staged: UnsafeMutablePointer<CChar>?

    init(_ request: NvCancellableRequestBox<ShareResult>) { self.request = request }
    deinit { nv_share_unstage(staged) }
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
    if box.request.finish() { return }
    if status == NV_SHARE_APPLE_OK {
        let outcome = ShareOutcome(rawValue: outcomeRaw) ?? .dismissed
        var activityType: String?
        if let activityPtr, activityLen > 0 {
            let capped = min(activityLen, Int(NV_MAX_SHARE_ACTIVITY_TYPE_BYTES))
            activityType = String(decoding: UnsafeBufferPointer(start: activityPtr, count: capped), as: UTF8.self)
        }
        box.request.completion(.success(ShareResult(outcome: outcome, activityType: activityType)))
    } else {
        box.request.completion(.failure(.status(status)))
    }
}

/// Apple (macOS `NSSharingServicePicker` / iOS `UIActivityViewController`) Swift 6 Direct-FFI
/// Share host leaf, backed by the canonical `NativeViewShareAppleCore` C/ObjC core.
public final class AppleShareHost: ShareProvider, Sendable {
    private let rawHandle: NvOpaqueHandle
    private let cancelState = NvCancellableRequestTracker<ShareResult>()
    private var raw: OpaquePointer { rawHandle.raw }

    public init() {
        guard let handle = nv_share_apple_create() else {
            preconditionFailure("nv_share_apple_create returned null")
        }
        self.rawHandle = NvOpaqueHandle(handle)
    }

    deinit {
        cancelState.markDestroyed()
        nv_share_apple_destroy(rawHandle.raw)
    }

    public func canShare(surface: NvSurfaceToken) throws -> Bool {
        _ = surface
        var can: UInt8 = 0
        let rc = nv_share_apple_can_share(raw, &can)
        if rc != NV_SHARE_APPLE_OK { throw DirectError.status(rc) }
        return can != 0
    }

    public func share(
        surface: NvSurfaceToken,
        requestId: UInt64,
        payload: SharePayload,
        completion: @escaping @Sendable (Result<ShareResult, DirectError>) -> Void
    ) {
        _ = surface
        guard let request = cancelState.registerOrSuppress(requestId: requestId, completion: completion) else { return }

        var paths = payload.filePaths
        let attachment = payload.attachment
        var attName: [UInt8] = [], attMime: [UInt8] = []
        if let file = attachment {
            attName = Array(file.name.utf8)
            attMime = Array(file.mimeType.utf8)
            guard paths.count < Int(NV_MAX_SHARE_FILE_PATHS),
                  nv_share_valid_attachment(attName, attName.count, attMime, attMime.count) != 0 else {
                request.deliver(.failure(.status(ModStatus.invalidArg.rawValue)))
                return
            }
            paths.append(file.name)
        }
        if paths.count > Int(NV_MAX_SHARE_FILE_PATHS) {
            request.deliver(.failure(.status(ModStatus.invalidArg.rawValue)))
            return
        }

        let titleBytes = payload.title.map { Array($0.utf8) } ?? []
        let textBytes = payload.text.map { Array($0.utf8) } ?? []
        let urlBytes = payload.url.map { Array($0.utf8) } ?? []
        let subjectBytes = payload.subject.map { Array($0.utf8) } ?? []
        let hasUrlField: Int32 = payload.url != nil ? 1 : 0

        func packPaths(_ list: [String]) -> ([UInt8], [Int], [Int]) {
            var flat: [UInt8] = [], offsets: [Int] = [], lens: [Int] = []
            offsets.reserveCapacity(list.count); lens.reserveCapacity(list.count)
            for p in list {
                let b = Array(p.utf8)
                offsets.append(flat.count); lens.append(b.count); flat.append(contentsOf: b)
            }
            return (flat, offsets, lens)
        }

        let (vFlat, vOff, vLen) = packPaths(paths)
        let valid: Int32 = titleBytes.withUnsafeBufferPointer { tb in
            textBytes.withUnsafeBufferPointer { xb in
                urlBytes.withUnsafeBufferPointer { ub in
                    subjectBytes.withUnsafeBufferPointer { sb in
                        vFlat.withUnsafeBufferPointer { fb in
                            let ptrs: [UnsafePointer<UInt8>?] = (0..<vOff.count).map { i in
                                vLen[i] > 0 ? fb.baseAddress?.advanced(by: vOff[i]) : nil
                            }
                            return ptrs.withUnsafeBufferPointer { pb in
                                vLen.withUnsafeBufferPointer { lb in
                                    nv_share_validate_raw_payload(
                                        tb.isEmpty ? nil : tb.baseAddress, tb.count,
                                        xb.isEmpty ? nil : xb.baseAddress, xb.count,
                                        ub.isEmpty ? nil : ub.baseAddress, ub.count, hasUrlField,
                                        sb.isEmpty ? nil : sb.baseAddress, sb.count,
                                        pb.isEmpty ? nil : pb.baseAddress, lb.isEmpty ? nil : lb.baseAddress, lb.count)
                                }
                            }
                        }
                    }
                }
            }
        }
        guard valid != 0 else {
            request.deliver(.failure(.status(ModStatus.invalidArg.rawValue)))
            return
        }

        let box = AppleShareCallbackBox(request)
        if let file = attachment {
            guard let path = nv_share_stage(attName, attName.count, attMime, attMime.count, file.data, file.data.count) else {
                request.deliver(.failure(.status(NV_SHARE_APPLE_IO_ERROR)))
                return
            }
            box.staged = path
            paths[paths.count - 1] = String(cString: path)
        }

        let (flatFiles, fileOffsets, fileLens) = packPaths(paths)
        let ctx = Unmanaged.passRetained(box).toOpaque()
        titleBytes.withUnsafeBufferPointer { tb in
            textBytes.withUnsafeBufferPointer { xb in
                urlBytes.withUnsafeBufferPointer { ub in
                    subjectBytes.withUnsafeBufferPointer { sb in
                        flatFiles.withUnsafeBufferPointer { fb in
                            let ptrs: [UnsafePointer<UInt8>?] = (0..<fileOffsets.count).map { i in
                                fileLens[i] > 0 ? fb.baseAddress?.advanced(by: fileOffsets[i]) : nil
                            }
                            ptrs.withUnsafeBufferPointer { pb in
                                fileLens.withUnsafeBufferPointer { lb in
                                    var cPayload = NvShareApplePayload(
                                        title: tb.isEmpty ? nil : tb.baseAddress, title_len: tb.count,
                                        text: xb.isEmpty ? nil : xb.baseAddress, text_len: xb.count,
                                        url: ub.isEmpty ? nil : ub.baseAddress, url_len: ub.count,
                                        subject: sb.isEmpty ? nil : sb.baseAddress, subject_len: sb.count,
                                        file_ptrs: pb.isEmpty ? nil : pb.baseAddress,
                                        file_lens: lb.isEmpty ? nil : lb.baseAddress, file_count: lb.count)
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

private let _nvRegisterShareOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: ShareDirectConstants.serviceId) {
        AppleShareHost()
    }
}()

@inline(__always)
internal func _nvEnsureShareRegistered() { _ = _nvRegisterShareOnce }
