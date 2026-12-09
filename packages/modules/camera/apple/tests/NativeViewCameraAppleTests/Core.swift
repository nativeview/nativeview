import CameraHybridAbi
import CNvAbi
import CoreVideo
import Foundation
import NativeViewCameraApple
import NativeViewCameraAppleCore
import NativeViewHost
import XCTest

final class NativeViewCameraAppleTests: XCTestCase {
    private let rootSurface = NvSurfaceToken(surface_id: 0, reload_gen: 0)

    func testDirectHostOpsContractAndWireToDirect() throws {
        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        XCTAssertEqual(ops.abi_version, UInt32(NV_DIRECT_ABI_VERSION))
        XCTAssertEqual(ops.interface_id, CameraDirectConstants.serviceId)
        XCTAssertEqual(ops.reserved, UInt32(NV_DIRECT_OPS_FLAG_SURFACE_SCOPED))
        XCTAssertEqual(ops.schema_hash, CameraDirectConstants.schemaHash)
        XCTAssertNotNil(ops.on_surface_teardown)

        // Capabilities POD (0-alloc).
        var caps = NvHybridCameraCapabilities()
        XCTAssertEqual(ops.capabilities(ops.host_ctx, rootSurface, &caps), ModStatus.ok.rawValue)

        // Check permission (video + audio).
        var perm: UInt8 = 99
        XCTAssertEqual(ops.check_permission(ops.host_ctx, rootSurface, 0, &perm), ModStatus.ok.rawValue)
        XCTAssertLessThanOrEqual(perm, 3)
        XCTAssertEqual(ops.check_permission(ops.host_ctx, rootSurface, 1, &perm), ModStatus.ok.rawValue)
        XCTAssertLessThanOrEqual(perm, 3)

        // List devices streams valid positional wire list.
        let devBox = CameraTestBytesBox()
        let listRc = ops.list_devices(
            ops.host_ctx, rootSurface, cameraTestCollectBytes, Unmanaged.passUnretained(devBox).toOpaque()
        )
        XCTAssertEqual(listRc, ModStatus.ok.rawValue)
        XCTAssertEqual(devBox.calls, 1)
        XCTAssertGreaterThanOrEqual(devBox.data.count, 4)

        // Unknown device ID -> NOT_FOUND.
        let fmtBox = CameraTestBytesBox()
        let bogus = Array("nonexistent-camera-id-9999".utf8)
        let fmtRc = bogus.withUnsafeBufferPointer { buf in
            ops.list_formats(
                ops.host_ctx, rootSurface, buf.baseAddress, buf.count, cameraTestCollectBytes,
                Unmanaged.passUnretained(fmtBox).toOpaque()
            )
        }
        XCTAssertEqual(fmtRc, ModStatus.notFound.rawValue)

        // Unknown session IDs -> clean NOT_FOUND / INVALID_ARG errors across all controls.
        XCTAssertEqual(ops.set_active(ops.host_ctx, rootSurface, 999, 1), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.close_session(ops.host_ctx, rootSurface, 999), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.set_zoom(ops.host_ctx, rootSurface, 999, 2.0), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.set_zoom(ops.host_ctx, rootSurface, 999, -1.0), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.set_torch(ops.host_ctx, rootSurface, 999, 0), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.set_torch(ops.host_ctx, rootSurface, 999, 99), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.focus_point(ops.host_ctx, rootSurface, 999, 0.5, 0.5), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.focus_point(ops.host_ctx, rootSurface, 999, 1.5, 0.5), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.set_exposure_bias(ops.host_ctx, rootSurface, 999, 0.0), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.pause_recording(ops.host_ctx, rootSurface, 999), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.resume_recording(ops.host_ctx, rootSurface, 999), ModStatus.notFound.rawValue)

        // All 5 L4 controls: invalid-arg & not-found checks.
        XCTAssertEqual(ops.ramp_zoom(ops.host_ctx, rootSurface, 999, 2.0, 1.5), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.ramp_zoom(ops.host_ctx, rootSurface, 999, 0.0, 1.5), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.ramp_zoom(ops.host_ctx, rootSurface, 999, 2.0, -1.0), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.cancel_zoom_ramp(ops.host_ctx, rootSurface, 999), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.set_manual_exposure(ops.host_ctx, rootSurface, 999, 200.0, 10_000_000), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.set_manual_exposure(ops.host_ctx, rootSurface, 999, 0.0, 10_000_000), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.set_manual_exposure(ops.host_ctx, rootSurface, 999, 200.0, 0), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.set_white_balance(ops.host_ctx, rootSurface, 999, 0, 5500.0, 0.0), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.set_white_balance(ops.host_ctx, rootSurface, 999, 99, 5500.0, 0.0), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.set_white_balance(ops.host_ctx, rootSurface, 999, 1, -100.0, 0.0), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.set_3a_lock(ops.host_ctx, rootSurface, 999, 1, 1, 0), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.set_3a_lock(ops.host_ctx, rootSurface, 999, 2, 0, 0), ModStatus.invalidArg.rawValue)

        // wireToDirect round-trip over raw ops pointer.
        let reply = CameraTestAsyncReplyBox()
        let wRc = CameraHostRegistration.wireToDirect(
            UnsafeRawPointer(host.opsPointer),
            rootSurface,
            42,
            CameraDirectConstants.method_capabilities,
            nil,
            0,
            cameraTestCollectAsync,
            Unmanaged.passUnretained(reply).toOpaque()
        )
        XCTAssertEqual(wRc, ModStatus.ok.rawValue)
        XCTAssertEqual(reply.calls, 1)
        XCTAssertEqual(reply.status, ModStatus.ok.rawValue)
        XCTAssertEqual(reply.bytes.count, 8)
    }

    func testZeroCopyPixelBufferEmitterAndRefcountBalance() throws {
        let host = AppleCameraHost()
        let pb = try cameraTestMakeNv12PixelBuffer(width: 160, height: 120, luma: 180, cb: 100, cr: 150)

        let box = CameraTestFrameBox()
        host.setFrameCallback(cameraTestCaptureFrame, ctx: Unmanaged.passUnretained(box).toOpaque())

        // Assert exact +1 / -1 retain-count symmetry across 10 consecutive emit/release cycles.
        // Evaluate `CFGetRetainCount(pb)` outside `XCTAssertEqual`'s `@autoclosure` so the
        // autoclosure itself does not retain `pb` during the measurement.
        let baseRefCount = CFGetRetainCount(pb)

        for i in 0..<10 {
            let rc = host.emitPixelBuffer(
                sessionId: 7,
                pixelBuffer: pb,
                timestampNs: 123_456_789 + UInt64(i),
                rotationDeg: 90,
                mirrored: true
            )
            XCTAssertEqual(rc, ModStatus.ok.rawValue)
            XCTAssertEqual(box.frames.count, 1)

            let (sid, frame) = box.frames.removeLast()
            XCTAssertEqual(sid, 7)
            XCTAssertEqual(frame.version, UInt8(NV_VIDEO_FRAME_VERSION))
            XCTAssertEqual(frame.plane_count, 2)
            XCTAssertEqual(frame.pixel_format, UInt8(NV_FRAME_PIXEL_FORMAT_NV12.rawValue))
            XCTAssertEqual(frame.backing_kind, UInt8(NV_FRAME_BACKING_CV_PIXEL_BUFFER.rawValue))
            XCTAssertEqual(frame.width, 160)
            XCTAssertEqual(frame.height, 120)
            XCTAssertEqual(frame.rotation_deg, 90)
            XCTAssertNotEqual(frame.flags & UInt8(NV_FRAME_FLAG_GPU_BACKED), 0)
            XCTAssertNotEqual(frame.flags & UInt8(NV_FRAME_FLAG_CPU_MAPPABLE), 0)
            XCTAssertNotEqual(frame.flags & UInt8(NV_FRAME_FLAG_MIRRORED), 0)
            XCTAssertNotEqual(frame.raw_handle, 0)
            XCTAssertNotEqual(frame.aux_handle, 0)
            let heldRefCount = CFGetRetainCount(pb)
            XCTAssertEqual(heldRefCount, baseRefCount + 1)

            // Verify CPU plane mapping + unmap callbacks work cleanly.
            var mapped = [NvMappedPlane](repeating: NvMappedPlane(), count: 3)
            var planeCount: UInt32 = 0
            let mapOk = mapped.withUnsafeMutableBufferPointer { buf in
                frame.map_cpu_fn!(frame.lease_ctx, buf.baseAddress, 3, &planeCount)
            }
            XCTAssertTrue(mapOk)
            XCTAssertEqual(planeCount, 2)
            XCTAssertEqual(mapped[0].data.pointee, 180)
            XCTAssertEqual(mapped[1].data.pointee, 100)
            XCTAssertEqual(mapped[1].data.advanced(by: 1).pointee, 150)
            frame.unmap_cpu_fn!(frame.lease_ctx)

            // Releasing the lease must return CVPixelBuffer retain count to exact baseline.
            frame.release_fn!(frame.lease_ctx)
            let releasedRefCount = CFGetRetainCount(pb)
            XCTAssertEqual(releasedRefCount, baseRefCount)
        }
    }

    func testSurfaceScopedTeardownAndPerSurfaceEventRouting() throws {
        let host = AppleCameraHost()
        let eventBox = CameraTestEventBox()
        host.setEventSink(NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(eventBox).toOpaque(),
            emit_fn: cameraTestCaptureEvent
        ))
        defer { host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil)) }

        let ops = host.opsPointer.pointee
        let teardown = try XCTUnwrap(ops.on_surface_teardown)
        let surfA = NvSurfaceToken(surface_id: 101, reload_gen: 1)
        let surfB = NvSurfaceToken(surface_id: 202, reload_gen: 3)

        let sidA = nv_camera_apple_core_insert_headless_session(host.rawCore, surfA)
        let sidB = nv_camera_apple_core_insert_headless_session(host.rawCore, surfB)
        XCTAssertNotEqual(sidA, 0)
        XCTAssertNotEqual(sidB, 0)
        XCTAssertNotEqual(sidA, sidB)

        // Surface B cannot mutate or close Surface A's session.
        XCTAssertEqual(ops.set_active(ops.host_ctx, surfB, sidA, 1), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.close_session(ops.host_ctx, surfB, sidA), ModStatus.notFound.rawValue)

        // Null surface teardown (even with non-zero reload_gen) must be ignored.
        teardown(ops.host_ctx, NvSurfaceToken(surface_id: 0, reload_gen: 99))
        XCTAssertEqual(ops.set_active(ops.host_ctx, surfA, sidA, 1), ModStatus.ok.rawValue)
        XCTAssertEqual(ops.set_active(ops.host_ctx, surfB, sidB, 1), ModStatus.ok.rawValue)

        // Teardown of surfA closes ONLY sidA; sidB stays alive and usable.
        teardown(ops.host_ctx, surfA)
        XCTAssertEqual(ops.set_active(ops.host_ctx, surfA, sidA, 0), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.close_session(ops.host_ctx, surfA, sidA), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.set_active(ops.host_ctx, surfB, sidB, 0), ModStatus.ok.rawValue)

        // Teardown of surfB then closes sidB.
        teardown(ops.host_ctx, surfB)
        XCTAssertEqual(ops.close_session(ops.host_ctx, surfB, sidB), ModStatus.notFound.rawValue)

        let stateEvents = eventBox.snapshot().compactMap { target, svc, evId, bytes -> (UInt32, UInt32, UInt32, UInt8)? in
            guard svc == CameraDirectConstants.serviceId,
                  evId == CameraDirectConstants.event_sessionStateChanged,
                  bytes.count == 5
            else { return nil }
            let sid = UInt32(bytes[0])
                | (UInt32(bytes[1]) << 8)
                | (UInt32(bytes[2]) << 16)
                | (UInt32(bytes[3]) << 24)
            return (target.surface_id, target.reload_gen, sid, bytes[4])
        }

        XCTAssertTrue(stateEvents.allSatisfy { sidSurf, gen, sid, _ in
            (sid == sidA && sidSurf == surfA.surface_id && gen == surfA.reload_gen)
                || (sid == sidB && sidSurf == surfB.surface_id && gen == surfB.reload_gen)
        }, "every per-session event must target its exact owning surface: \(stateEvents)")
        XCTAssertTrue(stateEvents.contains { $0 == (surfA.surface_id, surfA.reload_gen, sidA, CameraSessionState.ready.rawValue) })
        XCTAssertTrue(stateEvents.contains { $0 == (surfA.surface_id, surfA.reload_gen, sidA, CameraSessionState.closed.rawValue) })
        XCTAssertTrue(stateEvents.contains { $0 == (surfB.surface_id, surfB.reload_gen, sidB, CameraSessionState.ready.rawValue) })
        XCTAssertTrue(stateEvents.contains { $0 == (surfB.surface_id, surfB.reload_gen, sidB, CameraSessionState.closed.rawValue) })
    }
}
