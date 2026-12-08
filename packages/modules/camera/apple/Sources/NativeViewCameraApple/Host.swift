import CameraHybridAbi
import CNvAbi
import CoreVideo
import Foundation
import NativeViewCameraAppleCore
import NativeViewHost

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
