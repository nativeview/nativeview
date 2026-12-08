import CameraHybridAbi
import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewHost

private final class SyncBytesCollector: @unchecked Sendable {
    var bytes: [UInt8] = []
    var called = false
}

private let syncBytesTrampoline: NvBytesSink = { ctx, ptr, len in
    guard let ctx else { return }
    let box = Unmanaged<SyncBytesCollector>.fromOpaque(ctx).takeUnretainedValue()
    box.called = true
    if let ptr, len > 0 {
        box.bytes.append(contentsOf: UnsafeBufferPointer(start: ptr, count: len))
    }
}

/// Single-shot ownership box for C-ABI async completion callbacks (`NvAsyncBytesDone`).
///
/// Ownership contract: `invokeAsync` transfers a `+1` retained pointer (`Unmanaged.passRetained`)
/// to the C-ABI op. When the op returns `ModStatus.ok`, it owns that reference and must invoke
/// `asyncBytesTrampoline` exactly once, which consumes the `+1` reference via `takeRetainedValue()`.
/// When the op synchronously returns a non-OK status, `invokeAsync` releases the `+1` reference
/// immediately and the trampoline must not be invoked.
private final class AsyncCompletionBox: @unchecked Sendable {
    private let callback: @Sendable (Int32, [UInt8]) -> Void

    init(_ callback: @escaping @Sendable (Int32, [UInt8]) -> Void) {
        self.callback = callback
    }

    func finish(status: Int32, bytes: [UInt8]) {
        callback(status, bytes)
    }
}

private let asyncBytesTrampoline: NvAsyncBytesDone = { ctx, _, status, ptr, len in
    guard let ctx else { return }
    let box = Unmanaged<AsyncCompletionBox>.fromOpaque(ctx).takeRetainedValue()
    let bytes: [UInt8] = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    box.finish(status: status, bytes: bytes)
}

/// Typed Swift client over `AppleCameraHost`'s C-ABI `NvModCameraHostOps` table and generated wire codecs.
public final class AppleCameraOpsClient: @unchecked Sendable {
    public let host: AppleCameraHost

    public init(host: AppleCameraHost = AppleCameraHost()) {
        self.host = host
    }

    private var ops: NvModCameraHostOps { host.opsPointer.pointee }

    public func capabilities(surface: NvSurfaceToken) throws -> CameraCapabilities {
        guard let fn = ops.capabilities else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        var raw = NvHybridCameraCapabilities()
        let rc = fn(ops.host_ctx, surface, &raw)
        try checkStatus(rc)
        return try CameraCapabilities.fromAbi(raw)
    }

    public func checkPermission(surface: NvSurfaceToken, includeAudio: Bool) throws -> CameraPermissionState {
        guard let fn = ops.check_permission else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        var raw: NvHybridCameraPermissionState = 0
        let rc = fn(ops.host_ctx, surface, includeAudio ? 1 : 0, &raw)
        try checkStatus(rc)
        return try CameraPermissionState.decodeRaw(raw)
    }

    public func requestPermission(
        surface: NvSurfaceToken,
        requestId: UInt64,
        includeAudio: Bool,
        completion: @escaping @Sendable (Result<CameraPermissionState, DirectError>) -> Void
    ) {
        guard let fn = ops.request_permission else {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }
        invokeAsync(
            call: { doneCtx in
                fn(ops.host_ctx, surface, requestId, includeAudio ? 1 : 0, asyncBytesTrampoline, doneCtx)
            },
            decode: { bytes in
                var reader = WireReader(bytes)
                let raw = try reader.readU8()
                try reader.requireEnd()
                return try CameraPermissionState.decodeRaw(raw)
            },
            completion: completion
        )
    }

    public func listDevices(surface: NvSurfaceToken) throws -> [CameraDeviceInfo] {
        guard let fn = ops.list_devices else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        let collector = SyncBytesCollector()
        let rc = fn(ops.host_ctx, surface, syncBytesTrampoline, Unmanaged.passUnretained(collector).toOpaque())
        try checkStatus(rc)
        guard collector.called else { throw DirectError.status(ModStatus.codec.rawValue) }
        return try decodeWireList(collector.bytes, CameraDeviceInfo.decodeWire)
    }

    public func listFormats(surface: NvSurfaceToken, deviceId: String) throws -> [CameraFormatInfo] {
        guard let fn = ops.list_formats else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        let collector = SyncBytesCollector()
        var idCopy = deviceId
        let rc = idCopy.withUTF8 { buf in
            fn(
                ops.host_ctx,
                surface,
                buf.isEmpty ? nil : buf.baseAddress,
                buf.count,
                syncBytesTrampoline,
                Unmanaged.passUnretained(collector).toOpaque()
            )
        }
        try checkStatus(rc)
        guard collector.called else { throw DirectError.status(ModStatus.codec.rawValue) }
        return try decodeWireList(collector.bytes, CameraFormatInfo.decodeWire)
    }

    public func openSession(
        surface: NvSurfaceToken,
        requestId: UInt64,
        config: CameraSessionConfig,
        completion: @escaping @Sendable (Result<UInt32, DirectError>) -> Void
    ) {
        guard let fn = ops.open_session else {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }
        let encoded: [UInt8]
        do {
            var writer = WireWriter()
            try config.encodeWire(into: &writer)
            encoded = writer.bytes
        } catch {
            completion(.failure(.status(ModStatus.codec.rawValue)))
            return
        }
        invokeAsync(
            call: { doneCtx in
                encoded.withUnsafeBufferPointer { buf in
                    fn(
                        ops.host_ctx,
                        surface,
                        requestId,
                        buf.isEmpty ? nil : buf.baseAddress,
                        buf.count,
                        asyncBytesTrampoline,
                        doneCtx
                    )
                }
            },
            decode: { bytes in
                var reader = WireReader(bytes)
                let sid = try reader.readU32()
                try reader.requireEnd()
                return sid
            },
            completion: completion
        )
    }

    public func configureSession(
        surface: NvSurfaceToken,
        requestId: UInt64,
        sessionId: UInt32,
        config: CameraSessionConfig,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        guard let fn = ops.configure_session else {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }
        let encoded: [UInt8]
        do {
            var writer = WireWriter()
            try config.encodeWire(into: &writer)
            encoded = writer.bytes
        } catch {
            completion(.failure(.status(ModStatus.codec.rawValue)))
            return
        }
        invokeAsync(
            call: { doneCtx in
                encoded.withUnsafeBufferPointer { buf in
                    fn(
                        ops.host_ctx,
                        surface,
                        requestId,
                        sessionId,
                        buf.isEmpty ? nil : buf.baseAddress,
                        buf.count,
                        asyncBytesTrampoline,
                        doneCtx
                    )
                }
            },
            decode: { _ in () },
            completion: completion
        )
    }

    public func setActive(surface: NvSurfaceToken, sessionId: UInt32, active: Bool) throws {
        guard let fn = ops.set_active else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId, active ? 1 : 0))
    }

    public func closeSession(surface: NvSurfaceToken, sessionId: UInt32) throws {
        guard let fn = ops.close_session else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId))
    }

    public func setZoom(surface: NvSurfaceToken, sessionId: UInt32, zoom: Float) throws {
        guard let fn = ops.set_zoom else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId, zoom))
    }

    public func rampZoom(surface: NvSurfaceToken, sessionId: UInt32, zoom: Float, rate: Float) throws {
        guard let fn = ops.ramp_zoom else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId, zoom, rate))
    }

    public func cancelZoomRamp(surface: NvSurfaceToken, sessionId: UInt32) throws {
        guard let fn = ops.cancel_zoom_ramp else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId))
    }

    public func setTorch(surface: NvSurfaceToken, sessionId: UInt32, mode: CameraTorchMode) throws {
        guard let fn = ops.set_torch else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId, mode.rawValue))
    }

    public func focusPoint(surface: NvSurfaceToken, sessionId: UInt32, x: Float, y: Float) throws {
        guard let fn = ops.focus_point else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId, x, y))
    }

    public func setExposureBias(surface: NvSurfaceToken, sessionId: UInt32, ev: Float) throws {
        guard let fn = ops.set_exposure_bias else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId, ev))
    }

    public func setManualExposure(surface: NvSurfaceToken, sessionId: UInt32, iso: Float, durationNs: UInt64) throws {
        guard let fn = ops.set_manual_exposure else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId, iso, durationNs))
    }

    public func setWhiteBalance(
        surface: NvSurfaceToken,
        sessionId: UInt32,
        mode: CameraWhiteBalanceMode,
        temperatureK: Float,
        tint: Float
    ) throws {
        guard let fn = ops.set_white_balance else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId, mode.rawValue, temperatureK, tint))
    }

    public func set3aLock(
        surface: NvSurfaceToken,
        sessionId: UInt32,
        lockAf: Bool,
        lockAe: Bool,
        lockAwb: Bool
    ) throws {
        guard let fn = ops.set_3a_lock else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(
            fn(ops.host_ctx, surface, sessionId, lockAf ? 1 : 0, lockAe ? 1 : 0, lockAwb ? 1 : 0)
        )
    }

    public func takePhoto(
        surface: NvSurfaceToken,
        requestId: UInt64,
        sessionId: UInt32,
        opts: PhotoCaptureOptions,
        completion: @escaping @Sendable (Result<CapturedPhoto, DirectError>) -> Void
    ) {
        guard let fn = ops.take_photo else {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }
        let encoded: [UInt8]
        do {
            var writer = WireWriter()
            try opts.encodeWire(into: &writer)
            encoded = writer.bytes
        } catch {
            completion(.failure(.status(ModStatus.codec.rawValue)))
            return
        }
        invokeAsync(
            call: { doneCtx in
                encoded.withUnsafeBufferPointer { buf in
                    fn(
                        ops.host_ctx,
                        surface,
                        requestId,
                        sessionId,
                        buf.isEmpty ? nil : buf.baseAddress,
                        buf.count,
                        asyncBytesTrampoline,
                        doneCtx
                    )
                }
            },
            decode: { bytes in
                var reader = WireReader(bytes)
                let photo = try CapturedPhoto.decodeWire(from: &reader)
                try reader.requireEnd()
                return photo
            },
            completion: completion
        )
    }

    public func takeSnapshot(
        surface: NvSurfaceToken,
        requestId: UInt64,
        sessionId: UInt32,
        opts: SnapshotOptions,
        completion: @escaping @Sendable (Result<CapturedPhoto, DirectError>) -> Void
    ) {
        guard let fn = ops.take_snapshot else {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }
        let encoded: [UInt8]
        do {
            var writer = WireWriter()
            try opts.encodeWire(into: &writer)
            encoded = writer.bytes
        } catch {
            completion(.failure(.status(ModStatus.codec.rawValue)))
            return
        }
        invokeAsync(
            call: { doneCtx in
                encoded.withUnsafeBufferPointer { buf in
                    fn(
                        ops.host_ctx,
                        surface,
                        requestId,
                        sessionId,
                        buf.isEmpty ? nil : buf.baseAddress,
                        buf.count,
                        asyncBytesTrampoline,
                        doneCtx
                    )
                }
            },
            decode: { bytes in
                var reader = WireReader(bytes)
                let photo = try CapturedPhoto.decodeWire(from: &reader)
                try reader.requireEnd()
                return photo
            },
            completion: completion
        )
    }

    public func startRecording(
        surface: NvSurfaceToken,
        requestId: UInt64,
        sessionId: UInt32,
        opts: RecordingOptions,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        guard let fn = ops.start_recording else {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }
        let encoded: [UInt8]
        do {
            var writer = WireWriter()
            try opts.encodeWire(into: &writer)
            encoded = writer.bytes
        } catch {
            completion(.failure(.status(ModStatus.codec.rawValue)))
            return
        }
        invokeAsync(
            call: { doneCtx in
                encoded.withUnsafeBufferPointer { buf in
                    fn(
                        ops.host_ctx,
                        surface,
                        requestId,
                        sessionId,
                        buf.isEmpty ? nil : buf.baseAddress,
                        buf.count,
                        asyncBytesTrampoline,
                        doneCtx
                    )
                }
            },
            decode: { _ in () },
            completion: completion
        )
    }

    public func pauseRecording(surface: NvSurfaceToken, sessionId: UInt32) throws {
        guard let fn = ops.pause_recording else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId))
    }

    public func resumeRecording(surface: NvSurfaceToken, sessionId: UInt32) throws {
        guard let fn = ops.resume_recording else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        try checkStatus(fn(ops.host_ctx, surface, sessionId))
    }

    public func stopRecording(
        surface: NvSurfaceToken,
        requestId: UInt64,
        sessionId: UInt32,
        completion: @escaping @Sendable (Result<RecordedVideo, DirectError>) -> Void
    ) {
        guard let fn = ops.stop_recording else {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }
        invokeAsync(
            call: { doneCtx in
                fn(ops.host_ctx, surface, requestId, sessionId, asyncBytesTrampoline, doneCtx)
            },
            decode: { bytes in
                var reader = WireReader(bytes)
                let rec = try RecordedVideo.decodeWire(from: &reader)
                try reader.requireEnd()
                return rec
            },
            completion: completion
        )
    }

    public func getVideoEffects(surface: NvSurfaceToken, sessionId: UInt32) throws -> CameraVideoEffectsState {
        guard let fn = ops.get_video_effects else { throw DirectError.status(ModStatus.unsupported.rawValue) }
        let collector = SyncBytesCollector()
        let rc = fn(
            ops.host_ctx,
            surface,
            sessionId,
            syncBytesTrampoline,
            Unmanaged.passUnretained(collector).toOpaque()
        )
        try checkStatus(rc)
        guard collector.called else { throw DirectError.status(ModStatus.codec.rawValue) }
        var reader = WireReader(collector.bytes)
        let state = try CameraVideoEffectsState.decodeWire(from: &reader)
        try reader.requireEnd()
        return state
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        ops.cancel?(ops.host_ctx, surface, requestId)
    }

    public func onSurfaceTeardown(surface: NvSurfaceToken) {
        ops.on_surface_teardown?(ops.host_ctx, surface)
    }

    private func checkStatus(_ code: Int32) throws {
        if code != ModStatus.ok.rawValue {
            throw DirectError.status(code < 0 ? code : ModStatus.internalError.rawValue)
        }
    }

    private func decodeWireList<T>(
        _ bytes: [UInt8],
        _ decodeItem: (inout WireReader) throws -> T
    ) throws -> [T] {
        var reader = WireReader(bytes)
        let count = try reader.readU32()
        guard count <= wireDefaultMaxItems else {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
        var items: [T] = []
        items.reserveCapacity(Int(min(count, 256)))
        for _ in 0..<count {
            items.append(try decodeItem(&reader))
        }
        try reader.requireEnd()
        return items
    }

    private func invokeAsync<T: Sendable>(
        call: (UnsafeMutableRawPointer) -> Int32,
        decode: @escaping @Sendable ([UInt8]) throws -> T,
        completion: @escaping @Sendable (Result<T, DirectError>) -> Void
    ) {
        let box = AsyncCompletionBox { status, bytes in
            if status != ModStatus.ok.rawValue {
                completion(.failure(.status(status < 0 ? status : ModStatus.internalError.rawValue)))
                return
            }
            do {
                completion(.success(try decode(bytes)))
            } catch let err as DirectError {
                completion(.failure(err))
            } catch {
                completion(.failure(.status(ModStatus.codec.rawValue)))
            }
        }
        let retained = Unmanaged.passRetained(box).toOpaque()
        let rc = call(retained)
        if rc != ModStatus.ok.rawValue {
            Unmanaged<AsyncCompletionBox>.fromOpaque(retained).release()
            completion(.failure(.status(rc < 0 ? rc : ModStatus.internalError.rawValue)))
        }
    }
}
