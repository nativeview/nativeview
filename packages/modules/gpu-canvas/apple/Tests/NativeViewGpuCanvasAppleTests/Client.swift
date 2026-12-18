import CNvAbi
import Foundation
import NativeViewGpuCanvasApple
import NativeViewHost
import NativeViewHostAbi
import XCTest

private final class MemoryGpuSurfaceProvider: GpuSurfaceProvider, @unchecked Sendable {
    private struct State: Sendable {
        var cpuFrames: [UInt32: (CpuFrameDescriptor, [UInt8])] = [:]
        var gpuFrames: [UInt32: GpuFrameDescriptor] = [:]
        var removedSurfaces: [UInt32] = []
    }

    private let state = NvLockedState(State())

    func capabilities(surface: NvSurfaceToken) throws -> GpuSurfaceCapabilities {
        GpuSurfaceCapabilities(
            supported: true,
            supportsIosurface: true,
            supportsD3d11SharedHandle: false,
            supportsDmabuf: false,
            supportsAhardwareBuffer: false,
            supportsCpuFallback: true,
            preferredBacking: .iosurface,
            reserved0: 0
        )
    }

    func publishGpuFrame(surface: NvSurfaceToken, frame: GpuFrameDescriptor) throws {
        guard frame.surfaceId != 0, frame.width > 0, frame.height > 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        guard frame.backingKind == .iosurface else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        state.withLock { $0.gpuFrames[frame.surfaceId] = frame }
    }

    func publishCpuFrame(surface: NvSurfaceToken, frame: CpuFrameDescriptor, pixels: [UInt8]) throws {
        guard frame.surfaceId != 0, frame.width > 0, frame.height > 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let minBytes = Int(frame.strideBytes) * Int(frame.height)
        guard frame.strideBytes >= frame.width * 4, pixels.count >= minBytes else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        state.withLock { $0.cpuFrames[frame.surfaceId] = (frame, pixels) }
    }

    func removeSurface(surface: NvSurfaceToken, surfaceId: UInt32) throws {
        guard surfaceId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        state.withLock {
            $0.cpuFrames.removeValue(forKey: surfaceId)
            $0.gpuFrames.removeValue(forKey: surfaceId)
            $0.removedSurfaces.append(surfaceId)
        }
    }

    func cpuFrame(for surfaceId: UInt32) -> (CpuFrameDescriptor, [UInt8])? {
        state.withLock { $0.cpuFrames[surfaceId] }
    }

    func gpuFrame(for surfaceId: UInt32) -> GpuFrameDescriptor? {
        state.withLock { $0.gpuFrames[surfaceId] }
    }

    var removedCount: Int {
        state.withLock { $0.removedSurfaces.count }
    }
}

private final class WireGpuSurfaceTransport: NvServiceTransport, @unchecked Sendable {
    let backend = MemoryGpuSurfaceProvider()

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == GpuSurfaceDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let surf = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        switch methodId {
        case GpuSurfaceDirectConstants.methodCapabilities:
            guard request.isEmpty else { throw DirectError.status(ModStatus.codec.rawValue) }
            var w = WireWriter()
            try backend.capabilities(surface: surf).encodeWire(into: &w)
            return w.bytes
        case GpuSurfaceDirectConstants.methodPublishGpuFrame:
            var r = WireReader(request)
            let frame = try GpuFrameDescriptor.decodeWire(from: &r)
            try r.requireEnd()
            try backend.publishGpuFrame(surface: surf, frame: frame)
            return []
        case GpuSurfaceDirectConstants.methodPublishCpuFrame:
            var r = WireReader(request)
            let frame = try CpuFrameDescriptor.decodeWire(from: &r)
            let pixels = try r.readBytes()
            try r.requireEnd()
            try backend.publishCpuFrame(surface: surf, frame: frame, pixels: pixels)
            return []
        case GpuSurfaceDirectConstants.methodRemoveSurface:
            var r = WireReader(request)
            let sid = try r.readU32()
            try r.requireEnd()
            try backend.removeSurface(surface: surf, surfaceId: sid)
            return []
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(
        serviceId: UInt32,
        methodId: UInt32,
        request: [UInt8]
    ) async throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

final class GpuSurfaceClientTests: XCTestCase {
    override func tearDown() {
        NvServiceRegistry.shared.clear()
        super.tearDown()
    }

    func testInProcessAndDefaultRegistry() throws {
        NvServiceRegistry.shared.clear()

        let empty = GpuSurfaceClient()
        XCTAssertThrowsError(try empty.capabilities())

        let provider = MemoryGpuSurfaceProvider()
        NvServiceRegistry.shared.registerProvider(
            provider,
            for: GpuSurfaceDirectConstants.serviceId
        )

        let client = GpuSurfaceClient()
        let caps = try client.capabilities()
        XCTAssertTrue(caps.supported)
        XCTAssertTrue(caps.supportsIosurface)
        XCTAssertTrue(caps.supportsCpuFallback)
        XCTAssertEqual(caps.preferredBacking, .iosurface)

        let cpuFrame = CpuFrameDescriptor(
            surfaceId: 7,
            width: 2,
            height: 2,
            strideBytes: 8,
            pixelFormat: .rgba8,
            frameSeq: 1
        )
        try client.publishCpuFrame(frame: cpuFrame, pixels: [UInt8](repeating: 0xAA, count: 16))
        XCTAssertEqual(provider.cpuFrame(for: 7)?.0.frameSeq, 1)

        let gpuFrame = GpuFrameDescriptor(
            surfaceId: 7,
            width: 1920,
            height: 1080,
            strideBytes: 0,
            backingKind: .iosurface,
            pixelFormat: .bgra8,
            frameSeq: 2,
            rawHandle: 0x1F40,
            auxHandle: 99
        )
        try client.publishGpuFrame(gpuFrame)
        XCTAssertEqual(provider.gpuFrame(for: 7)?.auxHandle, 99)

        XCTAssertThrowsError(
            try client.publishGpuFrame(
                GpuFrameDescriptor(
                    surfaceId: 7,
                    width: 16,
                    height: 16,
                    backingKind: .dmaBuf,
                    pixelFormat: .bgra8
                )
            )
        )

        try client.removeSurface(7)
        XCTAssertNil(provider.cpuFrame(for: 7))
        XCTAssertNil(provider.gpuFrame(for: 7))
        XCTAssertEqual(provider.removedCount, 1)
    }

    func testWireTransport() throws {
        let tx = WireGpuSurfaceTransport()
        let client = GpuSurfaceClient(transport: tx)

        let caps = try client.capabilities()
        XCTAssertTrue(caps.supported)

        let frame = CpuFrameDescriptor(
            surfaceId: 9,
            width: 2,
            height: 2,
            strideBytes: 8,
            pixelFormat: .bgra8,
            frameSeq: 12
        )
        try client.publishCpuFrame(frame: frame, pixels: [UInt8](repeating: 0x33, count: 16))
        XCTAssertEqual(tx.backend.cpuFrame(for: 9)?.0.frameSeq, 12)

        XCTAssertThrowsError(try client.removeSurface(0))
        try client.removeSurface(9)
        XCTAssertNil(tx.backend.cpuFrame(for: 9))
    }

    func testLiveRuntimeRouterTransport() throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let provider = MemoryGpuSurfaceProvider()
        let reg = GpuSurfaceHostRegistration(provider)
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
            guard serviceId == GpuSurfaceDirectConstants.serviceId else {
                return NV_HOST_UNSUPPORTED.rawValue
            }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 {
                    box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len))
                }
            }
            let st = GpuSurfaceHostRegistration.wireToDirect(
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
        let client = GpuSurfaceClient(transport: router)

        let caps = try client.capabilities()
        XCTAssertTrue(caps.supported)
        XCTAssertEqual(caps.preferredBacking, .iosurface)

        let cpuFrame = CpuFrameDescriptor(
            surfaceId: 15,
            width: 2,
            height: 2,
            strideBytes: 8,
            pixelFormat: .rgba8,
            frameSeq: 42
        )
        try client.publishCpuFrame(frame: cpuFrame, pixels: [UInt8](repeating: 0x7F, count: 16))
        XCTAssertEqual(provider.cpuFrame(for: 15)?.0.frameSeq, 42)

        try client.removeSurface(15)
        XCTAssertNil(provider.cpuFrame(for: 15))
    }
}
