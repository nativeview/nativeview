import AVFoundation
import CameraHybridAbi
import CNveAbi
import CoreVideo
import Foundation
import NveCameraApple
import NveCameraAppleCore
import NveHost
import XCTest

private final class BytesBox: @unchecked Sendable {
    var data = Data()
    var calls = 0
}

private func collectBytes(ctx: UnsafeMutableRawPointer?, ptr: UnsafePointer<UInt8>?, len: Int) {
    guard let ctx else { return }
    let box = Unmanaged<BytesBox>.fromOpaque(ctx).takeUnretainedValue()
    box.calls += 1
    if let ptr, len > 0 {
        box.data.append(ptr, count: len)
    }
}

private final class AsyncReplyBox: @unchecked Sendable {
    var status: Int32 = -999
    var bytes: [UInt8] = []
    var calls = 0
}

private func collectAsync(
    ctx: UnsafeMutableRawPointer?,
    reqId: UInt64,
    status: Int32,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) {
    _ = reqId
    guard let ctx else { return }
    let box = Unmanaged<AsyncReplyBox>.fromOpaque(ctx).takeUnretainedValue()
    box.calls += 1
    box.status = status
    box.bytes = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
}

private final class FrameBox: @unchecked Sendable {
    var frames: [(UInt32, NveVideoFrame)] = []
}

private final class EventBox: @unchecked Sendable {
    private let lock = NSLock()
    private var items: [(NveSurfaceToken, UInt32, UInt32, [UInt8])] = []

    func append(target: NveSurfaceToken, serviceId: UInt32, eventId: UInt32, payload: [UInt8]) {
        lock.lock()
        items.append((target, serviceId, eventId, payload))
        lock.unlock()
    }

    func snapshot() -> [(NveSurfaceToken, UInt32, UInt32, [UInt8])] {
        lock.lock()
        let copy = items
        lock.unlock()
        return copy
    }
}

private func captureEvent(
    ctx: UnsafeMutableRawPointer?,
    target: NveSurfaceToken,
    serviceId: UInt32,
    eventId: UInt32,
    flags: UInt32,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) -> Int32 {
    _ = flags
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let box = Unmanaged<EventBox>.fromOpaque(ctx).takeUnretainedValue()
    let bytes = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    box.append(target: target, serviceId: serviceId, eventId: eventId, payload: bytes)
    return ModStatus.ok.rawValue
}

private func captureFrame(
    ctx: UnsafeMutableRawPointer?,
    sessionId: UInt32,
    frame: UnsafePointer<NveVideoFrame>?
) {
    guard let ctx, let frame else { return }
    let box = Unmanaged<FrameBox>.fromOpaque(ctx).takeUnretainedValue()
    box.frames.append((sessionId, frame.pointee))
}

private func makeNv12PixelBuffer(width: Int, height: Int, luma: UInt8, cb: UInt8, cr: UInt8) throws -> CVPixelBuffer {
    let attrs: [CFString: Any] = [
        kCVPixelBufferIOSurfacePropertiesKey: [:],
        kCVPixelBufferMetalCompatibilityKey: true,
    ]
    var pbOut: CVPixelBuffer?
    let st = CVPixelBufferCreate(
        kCFAllocatorDefault,
        width,
        height,
        kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
        attrs as CFDictionary,
        &pbOut
    )
    XCTAssertEqual(st, kCVReturnSuccess)
    let pb = try XCTUnwrap(pbOut)
    CVPixelBufferLockBaseAddress(pb, [])
    defer { CVPixelBufferUnlockBaseAddress(pb, []) }
    if let yBase = CVPixelBufferGetBaseAddressOfPlane(pb, 0) {
        let yStride = CVPixelBufferGetBytesPerRowOfPlane(pb, 0)
        memset(yBase, Int32(luma), yStride * height)
    }
    if let uvBase = CVPixelBufferGetBaseAddressOfPlane(pb, 1) {
        let uvStride = CVPixelBufferGetBytesPerRowOfPlane(pb, 1)
        let uvHeight = CVPixelBufferGetHeightOfPlane(pb, 1)
        let ptr = uvBase.assumingMemoryBound(to: UInt8.self)
        for row in 0..<uvHeight {
            let rowPtr = ptr.advanced(by: row * uvStride)
            var x = 0
            while x + 1 < width {
                rowPtr[x] = cb
                rowPtr[x + 1] = cr
                x += 2
            }
        }
    }
    return pb
}

final class NveCameraAppleTests: XCTestCase {
    private let rootSurface = NveSurfaceToken(surface_id: 0, reload_gen: 0)

    func testDirectHostOpsContractAndWireToDirect() throws {
        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        XCTAssertEqual(ops.abi_version, UInt32(NVE_DIRECT_ABI_VERSION))
        XCTAssertEqual(ops.interface_id, CameraDirectConstants.serviceId)
        XCTAssertEqual(ops.reserved, UInt32(NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED))
        XCTAssertEqual(ops.schema_hash, CameraDirectConstants.schemaHash)
        XCTAssertNotNil(ops.on_surface_teardown)

        // Capabilities POD (0-alloc).
        var caps = NveHybridCameraCapabilities()
        XCTAssertEqual(ops.capabilities(ops.host_ctx, rootSurface, &caps), ModStatus.ok.rawValue)

        // Check permission (video + audio).
        var perm: UInt8 = 99
        XCTAssertEqual(ops.check_permission(ops.host_ctx, rootSurface, 0, &perm), ModStatus.ok.rawValue)
        XCTAssertLessThanOrEqual(perm, 3)
        XCTAssertEqual(ops.check_permission(ops.host_ctx, rootSurface, 1, &perm), ModStatus.ok.rawValue)
        XCTAssertLessThanOrEqual(perm, 3)

        // List devices streams valid positional wire list.
        let devBox = BytesBox()
        let listRc = ops.list_devices(
            ops.host_ctx, rootSurface, collectBytes, Unmanaged.passUnretained(devBox).toOpaque()
        )
        XCTAssertEqual(listRc, ModStatus.ok.rawValue)
        XCTAssertEqual(devBox.calls, 1)
        XCTAssertGreaterThanOrEqual(devBox.data.count, 4)

        // Unknown device ID -> NOT_FOUND.
        let fmtBox = BytesBox()
        let bogus = Array("nonexistent-camera-id-9999".utf8)
        let fmtRc = bogus.withUnsafeBufferPointer { buf in
            ops.list_formats(
                ops.host_ctx, rootSurface, buf.baseAddress, buf.count, collectBytes,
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
        let reply = AsyncReplyBox()
        let wRc = CameraHostRegistration.wireToDirect(
            UnsafeRawPointer(host.opsPointer),
            rootSurface,
            42,
            CameraDirectConstants.method_capabilities,
            nil,
            0,
            collectAsync,
            Unmanaged.passUnretained(reply).toOpaque()
        )
        XCTAssertEqual(wRc, ModStatus.ok.rawValue)
        XCTAssertEqual(reply.calls, 1)
        XCTAssertEqual(reply.status, ModStatus.ok.rawValue)
        XCTAssertEqual(reply.bytes.count, 8)
    }

    func testZeroCopyPixelBufferEmitterAndRefcountBalance() throws {
        let host = AppleCameraHost()
        let pb = try makeNv12PixelBuffer(width: 160, height: 120, luma: 180, cb: 100, cr: 150)

        let box = FrameBox()
        host.setFrameCallback(captureFrame, ctx: Unmanaged.passUnretained(box).toOpaque())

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
            XCTAssertEqual(frame.version, UInt8(NVE_VIDEO_FRAME_VERSION))
            XCTAssertEqual(frame.plane_count, 2)
            XCTAssertEqual(frame.pixel_format, UInt8(NVE_FRAME_PIXEL_FORMAT_NV12.rawValue))
            XCTAssertEqual(frame.backing_kind, UInt8(NVE_FRAME_BACKING_CV_PIXEL_BUFFER.rawValue))
            XCTAssertEqual(frame.width, 160)
            XCTAssertEqual(frame.height, 120)
            XCTAssertEqual(frame.rotation_deg, 90)
            XCTAssertNotEqual(frame.flags & UInt8(NVE_FRAME_FLAG_GPU_BACKED), 0)
            XCTAssertNotEqual(frame.flags & UInt8(NVE_FRAME_FLAG_CPU_MAPPABLE), 0)
            XCTAssertNotEqual(frame.flags & UInt8(NVE_FRAME_FLAG_MIRRORED), 0)
            XCTAssertNotEqual(frame.raw_handle, 0)
            XCTAssertNotEqual(frame.aux_handle, 0)
            let heldRefCount = CFGetRetainCount(pb)
            XCTAssertEqual(heldRefCount, baseRefCount + 1)

            // Verify CPU plane mapping + unmap callbacks work cleanly.
            var mapped = [NveMappedPlane](repeating: NveMappedPlane(), count: 3)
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

    func testAVAssetWriterPauseResumeAdjustsPtsAndCancelDeletesPartialFile() async throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve-cam-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let outUrl = tmpDir.appendingPathComponent("pause_resume.mp4")
        var status: Int32 = -1
        let rec = try XCTUnwrap(
            outUrl.path.withCString { cPath in
                nve_camera_apple_recorder_start(cPath, 320, 240, 1_500_000, false, &status)
            }
        )
        XCTAssertEqual(status, ModStatus.ok.rawValue)

        let stepNs: Int64 = 33_333_333 // 30 fps
        var ptsNs: Int64 = 0
        for i in 0..<10 {
            let pb = try makeNv12PixelBuffer(width: 320, height: 240, luma: UInt8(60 + i * 10), cb: 128, cr: 128)
            XCTAssertEqual(
                nve_camera_apple_recorder_append_video_pb(rec, Unmanaged.passUnretained(pb).toOpaque(), ptsNs),
                ModStatus.ok.rawValue
            )
            ptsNs += stepNs
        }

        // Pause, feed 3 dropped frames across a 500ms pause gap, then resume and feed 10 more frames.
        XCTAssertEqual(nve_camera_apple_recorder_pause(rec), ModStatus.ok.rawValue)
        for _ in 0..<3 {
            let droppedPb = try makeNv12PixelBuffer(width: 320, height: 240, luma: 20, cb: 128, cr: 128)
            XCTAssertEqual(
                nve_camera_apple_recorder_append_video_pb(rec, Unmanaged.passUnretained(droppedPb).toOpaque(), ptsNs),
                ModStatus.ok.rawValue
            )
            ptsNs += stepNs
        }
        ptsNs += 500_000_000 // Advance clock by 500 ms across pause gap!
        XCTAssertEqual(nve_camera_apple_recorder_resume(rec), ModStatus.ok.rawValue)

        for i in 0..<10 {
            let pb = try makeNv12PixelBuffer(width: 320, height: 240, luma: UInt8(160 + i * 5), cb: 110, cr: 140)
            XCTAssertEqual(
                nve_camera_apple_recorder_append_video_pb(rec, Unmanaged.passUnretained(pb).toOpaque(), ptsNs),
                ModStatus.ok.rawValue
            )
            ptsNs += stepNs
        }

        var durMs: UInt64 = 0
        var bytesWritten: UInt64 = 0
        var outW: UInt32 = 0
        var outH: UInt32 = 0
        XCTAssertEqual(
            nve_camera_apple_recorder_stop(rec, &durMs, &bytesWritten, &outW, &outH),
            ModStatus.ok.rawValue
        )
        nve_camera_apple_recorder_destroy(rec)

        XCTAssertTrue(FileManager.default.fileExists(atPath: outUrl.path))
        XCTAssertGreaterThan(bytesWritten, 0)
        XCTAssertEqual(outW, 320)
        XCTAssertEqual(outH, 240)
        XCTAssertGreaterThanOrEqual(durMs, 500)
        XCTAssertLessThan(durMs, 900, "500ms pause gap must be excluded from reported duration (got \(durMs)ms)")

        // Verify resulting MP4 with AVURLAsset!
        let asset = AVURLAsset(url: outUrl)
        let isPlayable = try await asset.load(.isPlayable)
        let duration = try await asset.load(.duration)
        let tracks = try await asset.loadTracks(withMediaType: .video)
        XCTAssertTrue(isPlayable, "AVURLAsset must report playable MP4")
        XCTAssertEqual(tracks.count, 1)
        let naturalSize = try await tracks[0].load(.naturalSize)
        XCTAssertEqual(Int(naturalSize.width), 320)
        XCTAssertEqual(Int(naturalSize.height), 240)
        let assetSec = CMTimeGetSeconds(duration)
        XCTAssertGreaterThan(assetSec, 0.50, "Expected ~0.67s recorded content, got \(assetSec)s")
        XCTAssertLessThan(assetSec, 0.90, "500ms pause gap must be excluded from MP4 timeline (got \(assetSec)s)")

        // Cancel recording must delete the partial file from disk.
        let cancelUrl = tmpDir.appendingPathComponent("cancelled.mp4")
        var cancelSt: Int32 = -1
        let cancelRec = try XCTUnwrap(
            cancelUrl.path.withCString { cPath in
                nve_camera_apple_recorder_start(cPath, 320, 240, 1_000_000, false, &cancelSt)
            }
        )
        XCTAssertEqual(cancelSt, ModStatus.ok.rawValue)
        let pb0 = try makeNv12PixelBuffer(width: 320, height: 240, luma: 128, cb: 128, cr: 128)
        XCTAssertEqual(
            nve_camera_apple_recorder_append_video_pb(cancelRec, Unmanaged.passUnretained(pb0).toOpaque(), 0),
            ModStatus.ok.rawValue
        )
        XCTAssertEqual(nve_camera_apple_recorder_cancel(cancelRec), ModStatus.ok.rawValue)
        nve_camera_apple_recorder_destroy(cancelRec)
        XCTAssertFalse(
            FileManager.default.fileExists(atPath: cancelUrl.path),
            "cancel_recording must delete partial output file"
        )
    }

    func testSurfaceScopedTeardownAndPerSurfaceEventRouting() throws {
        let host = AppleCameraHost()
        let eventBox = EventBox()
        host.setEventSink(NveDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(eventBox).toOpaque(),
            emit_fn: captureEvent
        ))
        defer { host.setEventSink(NveDirectEventSink(sink_ctx: nil, emit_fn: nil)) }

        let ops = host.opsPointer.pointee
        let teardown = try XCTUnwrap(ops.on_surface_teardown)
        let surfA = NveSurfaceToken(surface_id: 101, reload_gen: 1)
        let surfB = NveSurfaceToken(surface_id: 202, reload_gen: 3)

        let sidA = nve_camera_apple_core_insert_headless_session(host.rawCore, surfA)
        let sidB = nve_camera_apple_core_insert_headless_session(host.rawCore, surfB)
        XCTAssertNotEqual(sidA, 0)
        XCTAssertNotEqual(sidB, 0)
        XCTAssertNotEqual(sidA, sidB)

        // Surface B cannot mutate or close Surface A's session.
        XCTAssertEqual(ops.set_active(ops.host_ctx, surfB, sidA, 1), ModStatus.notFound.rawValue)
        XCTAssertEqual(ops.close_session(ops.host_ctx, surfB, sidA), ModStatus.notFound.rawValue)

        // Null surface teardown (even with non-zero reload_gen) must be ignored.
        teardown(ops.host_ctx, NveSurfaceToken(surface_id: 0, reload_gen: 99))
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

    func testStopRecordingBeforeFirstFrameAndEdgeStates() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve-cam-edge-swift-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        // 1. Standalone recorder: stop before first frame completes cleanly with 0 bytes & no deadlock.
        let zeroUrl = tmpDir.appendingPathComponent("zero_frame.mp4")
        var st: Int32 = -1
        let zeroRec = try XCTUnwrap(
            zeroUrl.path.withCString { cPath in
                nve_camera_apple_recorder_start(cPath, 320, 240, 1_000_000, false, &st)
            }
        )
        XCTAssertEqual(st, ModStatus.ok.rawValue)
        var durMs: UInt64 = 99
        var bytesWritten: UInt64 = 99
        var w: UInt32 = 0
        var h: UInt32 = 0
        XCTAssertEqual(nve_camera_apple_recorder_stop(zeroRec, &durMs, &bytesWritten, &w, &h), ModStatus.ok.rawValue)
        nve_camera_apple_recorder_destroy(zeroRec)
        XCTAssertEqual(durMs, 0)
        XCTAssertEqual(bytesWritten, 0)
        XCTAssertFalse(FileManager.default.fileExists(atPath: zeroUrl.path))

        // 2. Headless session via NveModCameraHostOps: start_recording -> stop_recording before first frame.
        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        let surf = NveSurfaceToken(surface_id: 501, reload_gen: 1)
        let sid = nve_camera_apple_core_insert_headless_session(host.rawCore, surf)
        XCTAssertNotEqual(sid, 0)

        let opsUrl = tmpDir.appendingPathComponent("ops_zero_frame.mp4")
        let opts = RecordingOptions(
            outputPath: opsUrl.path,
            enableAudio: false,
            maxDurationMs: 0,
            maxFileSizeBytes: 0,
            videoBitrateBps: 1_000_000
        )
        var enc = WireWriter()
        try opts.encodeWire(into: &enc)
        let optsBytes = enc.bytes

        final class SyncReply: @unchecked Sendable {
            let sem = DispatchSemaphore(value: 0)
            var status: Int32 = -999
        }
        let startReply = SyncReply()
        let startDone: NveAsyncBytesDone = { ctx, _, s, _, _ in
            guard let ctx else { return }
            let box = Unmanaged<SyncReply>.fromOpaque(ctx).takeUnretainedValue()
            box.status = s
            box.sem.signal()
        }
        let startRc = optsBytes.withUnsafeBufferPointer { buf in
            ops.start_recording(
                ops.host_ctx, surf, 1, sid, buf.baseAddress, buf.count, startDone,
                Unmanaged.passUnretained(startReply).toOpaque()
            )
        }
        XCTAssertEqual(startRc, ModStatus.ok.rawValue)
        XCTAssertEqual(startReply.sem.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(startReply.status, ModStatus.ok.rawValue)

        let stopReply = SyncReply()
        let stopRc = ops.stop_recording(
            ops.host_ctx, surf, 2, sid, startDone, Unmanaged.passUnretained(stopReply).toOpaque()
        )
        XCTAssertEqual(stopRc, ModStatus.ok.rawValue)
        XCTAssertEqual(stopReply.sem.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(stopReply.status, ModStatus.ok.rawValue)
        XCTAssertEqual(ops.close_session(ops.host_ctx, surf, sid), ModStatus.ok.rawValue)

        // 3. Pause before first frame, idempotent double pause/resume, cancel while paused,
        //    and post-cancel pause/resume rejection.
        let edgeUrl = tmpDir.appendingPathComponent("edge_pause.mp4")
        let pb = try makeNv12PixelBuffer(width: 320, height: 240, luma: 120, cb: 128, cr: 128)
        let edgeRec = try XCTUnwrap(
            edgeUrl.path.withCString { cPath in
                nve_camera_apple_recorder_start(cPath, 320, 240, 1_000_000, false, &st)
            }
        )
        XCTAssertEqual(nve_camera_apple_recorder_pause(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(nve_camera_apple_recorder_pause(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(
            nve_camera_apple_recorder_append_video_pb(edgeRec, Unmanaged.passUnretained(pb).toOpaque(), 0),
            ModStatus.ok.rawValue
        )
        XCTAssertEqual(nve_camera_apple_recorder_resume(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(nve_camera_apple_recorder_resume(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(
            nve_camera_apple_recorder_append_video_pb(edgeRec, Unmanaged.passUnretained(pb).toOpaque(), 100_000_000),
            ModStatus.ok.rawValue
        )
        XCTAssertEqual(nve_camera_apple_recorder_pause(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(nve_camera_apple_recorder_cancel(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(nve_camera_apple_recorder_pause(edgeRec), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(nve_camera_apple_recorder_resume(edgeRec), ModStatus.invalidArg.rawValue)
        nve_camera_apple_recorder_destroy(edgeRec)
        XCTAssertFalse(FileManager.default.fileExists(atPath: edgeUrl.path))
    }

    func testConcurrentAppendVsStopAndCancelStress() throws {
        struct SendableStressBox: @unchecked Sendable {
            let rec: OpaquePointer
            let pb: UnsafeMutableRawPointer
        }
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve-cam-stress-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let pb = try makeNv12PixelBuffer(width: 160, height: 120, luma: 128, cb: 128, cr: 128)
        let rawPb = Unmanaged.passUnretained(pb).toOpaque()
        let q = DispatchQueue(label: "nve.test.camera.stress", attributes: .concurrent)

        for iter in 0..<12 {
            let outUrl = tmpDir.appendingPathComponent("stress_\(iter).mp4")
            var st: Int32 = -1
            let rec = try XCTUnwrap(
                outUrl.path.withCString { cPath in
                    nve_camera_apple_recorder_start(cPath, 160, 120, 800_000, false, &st)
                }
            )
            XCTAssertEqual(st, ModStatus.ok.rawValue)
            let box = SendableStressBox(rec: rec, pb: rawPb)

            let group = DispatchGroup()
            group.enter()
            q.async {
                for f in 0..<20 {
                    _ = nve_camera_apple_recorder_append_video_pb(box.rec, box.pb, Int64(f) * 33_333_333)
                    if f == 4 { _ = nve_camera_apple_recorder_pause(box.rec) }
                    if f == 8 { _ = nve_camera_apple_recorder_resume(box.rec) }
                }
                group.leave()
            }
            group.enter()
            q.async {
                if iter % 2 == 0 {
                    var d: UInt64 = 0, b: UInt64 = 0, w: UInt32 = 0, h: UInt32 = 0
                    _ = nve_camera_apple_recorder_stop(box.rec, &d, &b, &w, &h)
                } else {
                    _ = nve_camera_apple_recorder_cancel(box.rec)
                }
                group.leave()
            }
            XCTAssertEqual(group.wait(timeout: .now() + 10), .success)
            nve_camera_apple_recorder_destroy(rec)
        }
    }

    func testVolumeCapacityAndDiskFullAutoStop() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve-cam-disk-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let avail = tmpDir.path.withCString { cPath in
            nve_camera_apple_volume_available_bytes(cPath)
        }
        XCTAssertGreaterThan(avail, 1024 * 1024, "temp volume must report positive available capacity")

        let outUrl = tmpDir.appendingPathComponent("disk_stop.mp4")
        var st: Int32 = -1
        let rec = try XCTUnwrap(
            outUrl.path.withCString { cPath in
                nve_camera_apple_recorder_start_ex(cPath, 160, 120, 800_000, false, false, &st)
            }
        )
        XCTAssertEqual(st, ModStatus.ok.rawValue)
        // Force disk-full auto-stop threshold above volume capacity.
        nve_camera_apple_recorder_set_min_disk_bytes(rec, UInt64.max)

        let pb = try makeNv12PixelBuffer(width: 160, height: 120, luma: 128, cb: 128, cr: 128)
        let rawPb = Unmanaged.passUnretained(pb).toOpaque()
        var sawDiskFull = false
        for f in 0..<20 {
            let rc = nve_camera_apple_recorder_append_video_pb(rec, rawPb, Int64(f) * 33_333_333)
            if rc == ModStatus.ioError.rawValue {
                sawDiskFull = true
                break
            }
        }
        XCTAssertTrue(sawDiskFull, "recorder must auto-stop with IoError once free disk drops below min_stop_bytes")
        _ = nve_camera_apple_recorder_cancel(rec)
        nve_camera_apple_recorder_destroy(rec)
    }
}
