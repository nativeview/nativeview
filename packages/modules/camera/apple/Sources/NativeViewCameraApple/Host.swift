import CameraHybridAbi
import CNvAbi
import CoreVideo
import Foundation
import NativeViewCameraAppleCore
import NativeViewHost
import NativeViewHostAbi

private final class _AppleCameraWireTransport: NvServiceTransport, @unchecked Sendable {
    private let host: AppleCameraHost
    private let surface: NvSurfaceToken
    private let nextReqId = NvLockedState<UInt64>(1)

    init(host: AppleCameraHost, surface: NvSurfaceToken) {
        self.host = host
        self.surface = surface
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == CameraDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let reqId = nextReqId.withLock { id -> UInt64 in let cur = id; id &+= 1; return cur }
        let box = NvLockedState<Result<[UInt8], DirectError>?>(nil)
        let boxPtr = Unmanaged.passUnretained(box).toOpaque()
        let onDone: NvAsyncBytesDone = { ctx, _, status, ptr, len in
            guard let ctx else { return }
            let slot = Unmanaged<NvLockedState<Result<[UInt8], DirectError>?>>.fromOpaque(ctx).takeUnretainedValue()
            if status == ModStatus.ok.rawValue || status == ModStatus.okNone.rawValue {
                let bytes: [UInt8] = (len > 0 && ptr != nil)
                    ? Array(UnsafeBufferPointer(start: ptr!, count: len))
                    : []
                slot.withLock { $0 = .success(bytes) }
            } else {
                slot.withLock { $0 = .failure(.status(status < 0 ? status : ModStatus.internalError.rawValue)) }
            }
        }
        let rc = request.withUnsafeBufferPointer { buf in
            CameraHostRegistration.wireToDirect(
                UnsafeRawPointer(host.opsPointer),
                surface,
                reqId,
                methodId,
                buf.isEmpty ? nil : buf.baseAddress,
                buf.count,
                onDone,
                boxPtr
            )
        }
        if rc < 0 { throw DirectError.status(rc) }
        guard let outcome = box.withLock({ $0 }) else {
            throw DirectError.status(ModStatus.internalError.rawValue)
        }
        return try outcome.get()
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        guard serviceId == CameraDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let reqId = nextReqId.withLock { id -> UInt64 in let cur = id; id &+= 1; return cur }
        return try await withCheckedThrowingContinuation { cont in
            final class Box: @unchecked Sendable {
                var cont: CheckedContinuation<[UInt8], Error>?
                init(_ cont: CheckedContinuation<[UInt8], Error>) { self.cont = cont }
            }
            let boxPtr = Unmanaged.passRetained(Box(cont)).toOpaque()
            let onDone: NvAsyncBytesDone = { ctx, _, status, ptr, len in
                guard let ctx else { return }
                let b = Unmanaged<Box>.fromOpaque(ctx).takeRetainedValue()
                guard let c = b.cont else { return }
                b.cont = nil
                if status == ModStatus.ok.rawValue || status == ModStatus.okNone.rawValue {
                    let bytes: [UInt8] = (len > 0 && ptr != nil)
                        ? Array(UnsafeBufferPointer(start: ptr!, count: len))
                        : []
                    c.resume(returning: bytes)
                } else {
                    c.resume(throwing: DirectError.status(status < 0 ? status : ModStatus.internalError.rawValue))
                }
            }
            let rc = request.withUnsafeBufferPointer { buf in
                CameraHostRegistration.wireToDirect(
                    UnsafeRawPointer(host.opsPointer),
                    surface,
                    reqId,
                    methodId,
                    buf.isEmpty ? nil : buf.baseAddress,
                    buf.count,
                    onDone,
                    boxPtr
                )
            }
            if rc < 0 {
                let b = Unmanaged<Box>.fromOpaque(boxPtr).takeRetainedValue()
                if let c = b.cont {
                    b.cont = nil
                    c.resume(throwing: DirectError.status(rc))
                }
            }
        }
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

/// Thin Swift 6 Direct-FFI lifecycle wrapper over the canonical `NativeViewCameraAppleCore` C/ObjC core.
///
/// Registers `NativeViewCameraAppleCore`'s codegen'd `NvModCameraHostOps` directly without duplicating
/// per-method marshalling, and exposes native-only `AVCaptureVideoPreviewLayer` and zero-copy
/// `CVPixelBuffer` hooks.
public final class AppleCameraHost: @unchecked Sendable {
    private let core: OpaquePointer
    private let opsPtr: UnsafePointer<NvModCameraHostOps>
    private let lock = NSLock()
    private var unregFn: NvDirectUnregisterOpsFn?
    private var isRegistered = false

    public init() {
        guard let raw = nv_camera_apple_core_create(),
              let ops = nv_camera_apple_core_host_ops(raw)
        else {
            preconditionFailure("nv_camera_apple_core_create failed")
        }
        self.core = raw
        self.opsPtr = ops
    }

    deinit {
        unregister()
        nv_camera_apple_core_destroy(core)
    }

    public var rawCore: OpaquePointer { core }
    public var opsPointer: UnsafePointer<NvModCameraHostOps> { opsPtr }

    /// Returns a `CameraClient` calling this `AppleCameraHost`'s C/ObjC core directly over
    /// `CameraHostRegistration.wireToDirect` with zero runtime-router hop.
    public func client(surface: NvSurfaceToken = NvSurfaceToken(surface_id: 1, reload_gen: 0)) -> CameraClient {
        CameraClient(transport: _AppleCameraWireTransport(host: self, surface: surface))
    }

    /// Registers this `AppleCameraHost` as the default transport so zero-argument `CameraClient()` resolves to it.
    public func registerDefault(surface: NvSurfaceToken = NvSurfaceToken(surface_id: 1, reload_gen: 0)) {
        NvServiceRegistry.shared.setDefaultTransport(_AppleCameraWireTransport(host: self, surface: surface))
    }

    public func setEventSink(_ sink: NvDirectEventSink) {
        nv_camera_apple_core_set_event_sink(core, sink)
    }

    @discardableResult
    public func clearEventSink(ifContextMatches expectedCtx: UnsafeRawPointer?) -> Bool {
        nv_camera_apple_core_clear_event_sink_if_ctx(core, expectedCtx)
    }

    public func setFrameCallback(_ callback: NvCameraAppleFrameFn?, ctx: UnsafeMutableRawPointer? = nil) {
        nv_camera_apple_core_set_frame_callback(core, callback, ctx)
    }

    @discardableResult
    public func register(
        with regFn: NvDirectRegisterOpsFn,
        unregister unregFn: NvDirectUnregisterOpsFn? = nil,
        wireRegister wireRegFn: NvDirectRegisterWireBridgeFn? = nil
    ) -> Int32 {
        lock.lock()
        defer { lock.unlock() }
        let rc = regFn(
            CameraDirectConstants.serviceId,
            CameraDirectConstants.schemaHash,
            UnsafeRawPointer(opsPtr),
            MemoryLayout<NvModCameraHostOps>.stride
        )
        if rc >= 0 {
            self.unregFn = unregFn
            self.isRegistered = true
            if let wf = wireRegFn {
                _ = wf(
                    CameraDirectConstants.serviceId,
                    CameraDirectConstants.schemaHash,
                    CameraHostRegistration.wireToDirect
                )
            }
        }
        return rc
    }

    public func unregister() {
        nv_camera_apple_core_set_event_sink(core, NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        lock.lock()
        let active = isRegistered
        let fn = unregFn
        isRegistered = false
        unregFn = nil
        lock.unlock()
        if active, let fn {
            _ = fn(
                CameraDirectConstants.serviceId,
                CameraDirectConstants.schemaHash,
                UnsafeRawPointer(opsPtr)
            )
        }
    }

    @discardableResult
    public func attachPreview(
        sessionId: UInt32,
        targetViewOrLayer: UnsafeMutableRawPointer,
        isLayer: Bool,
        resizeMode: UInt8 = 0,
        mirrorMode: UInt8 = 0,
        orientationLock: UInt8 = 0
    ) -> Int32 {
        nv_camera_apple_core_attach_preview(
            core, sessionId, targetViewOrLayer, isLayer, resizeMode, mirrorMode, orientationLock
        )
    }

    public func detachPreview(targetViewOrLayer: UnsafeMutableRawPointer, isLayer: Bool) {
        nv_camera_apple_core_detach_preview(core, targetViewOrLayer, isLayer)
    }

    public func updatePreviewLayout(
        targetViewOrLayer: UnsafeMutableRawPointer,
        isLayer: Bool,
        resizeMode: UInt8,
        mirrorMode: UInt8,
        orientationLock: UInt8
    ) {
        nv_camera_apple_core_update_preview_layout(
            core, targetViewOrLayer, isLayer, resizeMode, mirrorMode, orientationLock
        )
    }

    public func updatePreviewFraming(
        targetViewOrLayer: UnsafeMutableRawPointer,
        isLayer: Bool,
        resizeMode: UInt8,
        mirrorMode: UInt8,
        orientationLock: UInt8,
        positionX: Float = 0.5,
        positionY: Float = 0.5,
        viewX: Float = 0.0,
        viewY: Float = 0.0,
        viewW: Float = 1.0,
        viewH: Float = 1.0
    ) {
        var framing = NvCameraApplePreviewFraming(
            position_x: positionX,
            position_y: positionY,
            view_x: viewX,
            view_y: viewY,
            view_w: viewW,
            view_h: viewH
        )
        nv_camera_apple_core_update_preview_framing(
            core, targetViewOrLayer, isLayer, resizeMode, mirrorMode, orientationLock, &framing
        )
    }

    @discardableResult
    public func emitPixelBuffer(
        sessionId: UInt32,
        pixelBuffer: CVPixelBuffer,
        timestampNs: UInt64,
        rotationDeg: UInt16 = 0,
        mirrored: Bool = false
    ) -> Int32 {
        let rawPb = Unmanaged.passUnretained(pixelBuffer).toOpaque()
        return nv_camera_apple_core_emit_pixel_buffer(
            core, sessionId, rawPb, timestampNs, rotationDeg, mirrored
        )
    }
}
