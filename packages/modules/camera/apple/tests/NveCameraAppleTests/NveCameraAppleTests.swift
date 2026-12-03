import AVFoundation
import CameraHybridAbi
import CNveAbi
import CoreGraphics
import CoreVideo
import Foundation
import ImageIO
import NveCameraApple
import NveCameraAppleCore
import NveHost
import UniformTypeIdentifiers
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

    func testVolumeCapacityAndDiskFullAutoStop() async throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve-cam-disk-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        var checkedAvail: UInt64 = 0
        let okValid = tmpDir.path.withCString { cPath in
            nve_camera_apple_volume_available_bytes_checked(cPath, &checkedAvail)
        }
        XCTAssertTrue(okValid, "checked volume query must succeed on temp directory")
        XCTAssertGreaterThan(checkedAvail, 1024 * 1024, "temp volume must report positive available capacity")

        // Error sentinel must be distinct from 0 bytes free.
        var errOut: UInt64 = 12345
        XCTAssertFalse(nve_camera_apple_volume_available_bytes_checked(nil, &errOut))
        XCTAssertEqual(errOut, 0)
        var emptyOut: UInt64 = 12345
        XCTAssertFalse("".withCString { nve_camera_apple_volume_available_bytes_checked($0, &emptyOut) })
        XCTAssertEqual(emptyOut, 0)

        let outUrl = tmpDir.appendingPathComponent("disk_stop.mp4")
        var st: Int32 = -1
        let rec = try XCTUnwrap(
            outUrl.path.withCString { cPath in
                nve_camera_apple_recorder_start_ex(cPath, 160, 120, 800_000, false, false, &st)
            }
        )
        XCTAssertEqual(st, ModStatus.ok.rawValue)

        // Write 3 frames first so AVAssetWriter starts a session before hitting the disk threshold.
        let pb = try makeNv12PixelBuffer(width: 160, height: 120, luma: 128, cb: 128, cr: 128)
        let rawPb = Unmanaged.passUnretained(pb).toOpaque()
        for f in 0..<3 {
            XCTAssertEqual(
                nve_camera_apple_recorder_append_video_pb(rec, rawPb, Int64(f) * 33_333_333),
                ModStatus.ok.rawValue
            )
        }
        // Force disk-full auto-stop threshold above volume capacity.
        nve_camera_apple_recorder_set_min_disk_bytes(rec, UInt64.max)

        var sawDiskFull = false
        for f in 3..<25 {
            let rc = nve_camera_apple_recorder_append_video_pb(rec, rawPb, Int64(f) * 33_333_333)
            if rc == ModStatus.ioError.rawValue {
                sawDiskFull = true
                break
            }
        }
        XCTAssertTrue(sawDiskFull, "recorder must auto-stop with IoError once free disk drops below min_stop_bytes")

        // Calling stop after disk-full auto-finalize must succeed and yield a playable finalized MP4.
        var durMs: UInt64 = 0, bytesWritten: UInt64 = 0, outW: UInt32 = 0, outH: UInt32 = 0
        XCTAssertEqual(
            nve_camera_apple_recorder_stop(rec, &durMs, &bytesWritten, &outW, &outH),
            ModStatus.ok.rawValue
        )
        nve_camera_apple_recorder_destroy(rec)
        XCTAssertGreaterThan(bytesWritten, 0)
        let asset = AVURLAsset(url: outUrl)
        let isPlayable = try await asset.load(.isPlayable)
        XCTAssertTrue(isPlayable, "disk-full auto-finalized MP4 must be playable")
    }

    func testExifExtractionAndOrientationPreservingStripping() throws {
        // Build a 16x12 RGB CGImage and encode JPEG with Orientation=6 + EXIF + GPS + TIFF.
        let cs = CGColorSpaceCreateDeviceRGB()
        let ctx = try XCTUnwrap(CGContext(
            data: nil, width: 16, height: 12, bitsPerComponent: 8, bytesPerRow: 16 * 4,
            space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ))
        ctx.setFillColor(red: 0.2, green: 0.6, blue: 0.9, alpha: 1.0)
        ctx.fill(CGRect(x: 0, y: 0, width: 16, height: 12))
        let cgImg = try XCTUnwrap(ctx.makeImage())

        let jpegData = NSMutableData()
        let dst = try XCTUnwrap(CGImageDestinationCreateWithData(
            jpegData, UTType.jpeg.identifier as CFString, 1, nil
        ))
        let props: [CFString: Any] = [
            kCGImagePropertyOrientation: 6,
            kCGImagePropertyExifDictionary: [
                kCGImagePropertyExifISOSpeedRatings: [400],
                kCGImagePropertyExifExposureTime: 0.01,
                kCGImagePropertyExifFNumber: 1.8,
                kCGImagePropertyExifFocalLength: 26.0,
            ],
            kCGImagePropertyGPSDictionary: [
                kCGImagePropertyGPSLatitude: 37.7749,
                kCGImagePropertyGPSLongitude: 122.4194,
            ],
            kCGImagePropertyTIFFDictionary: [
                kCGImagePropertyTIFFMake: "TestCam",
                kCGImagePropertyTIFFOrientation: 6,
            ],
        ]
        CGImageDestinationAddImage(dst, cgImg, props as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(dst))

        // 1. Verify full EXIF + orientation extraction.
        var exif = NveCameraApplePhotoExif()
        let bytes = jpegData as Data
        bytes.withUnsafeBytes { raw in
            let ptr = raw.bindMemory(to: UInt8.self).baseAddress
            nve_camera_apple_extract_photo_exif(ptr, bytes.count, &exif)
        }
        XCTAssertEqual(exif.width, 16)
        XCTAssertEqual(exif.height, 12)
        XCTAssertTrue(exif.has_orientation)
        XCTAssertEqual(exif.orientation_deg, 90)
        XCTAssertEqual(exif.iso, 400.0, accuracy: 0.5)
        XCTAssertEqual(exif.exposure_duration_ns, 10_000_000)
        XCTAssertEqual(exif.aperture_f_number, 1.8, accuracy: 0.05)
        XCTAssertEqual(exif.focal_length_mm, 26.0, accuracy: 0.1)

        // 2. Strip EXIF/GPS/TIFF metadata and verify portrait orientation=6 survives intact.
        var strippedPtr: UnsafeMutablePointer<UInt8>?
        let strippedLen = bytes.withUnsafeBytes { raw in
            let ptr = raw.bindMemory(to: UInt8.self).baseAddress
            return nve_camera_apple_strip_exif_preserving_orientation(ptr, bytes.count, &strippedPtr)
        }
        defer { nve_camera_apple_free_bytes(strippedPtr) }
        XCTAssertGreaterThan(strippedLen, 0)
        let strippedData = Data(bytes: try XCTUnwrap(strippedPtr), count: strippedLen)

        let src = try XCTUnwrap(CGImageSourceCreateWithData(strippedData as CFData, nil))
        let outProps = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any])
        XCTAssertEqual(outProps[kCGImagePropertyOrientation] as? Int, 6, "portrait orientation must survive EXIF stripping")
        XCTAssertNil(outProps[kCGImagePropertyGPSDictionary], "GPS dictionary must be stripped")
        if let outExif = outProps[kCGImagePropertyExifDictionary] as? [CFString: Any] {
            XCTAssertNil(outExif[kCGImagePropertyExifISOSpeedRatings])
            XCTAssertNil(outExif[kCGImagePropertyExifExposureTime])
        }
        if let outTiff = outProps[kCGImagePropertyTIFFDictionary] as? [CFString: Any] {
            XCTAssertNil(outTiff[kCGImagePropertyTIFFMake], "TIFF camera make must be stripped")
        }

        var postExif = NveCameraApplePhotoExif()
        strippedData.withUnsafeBytes { raw in
            nve_camera_apple_extract_photo_exif(raw.bindMemory(to: UInt8.self).baseAddress, strippedData.count, &postExif)
        }
        XCTAssertTrue(postExif.has_orientation)
        XCTAssertEqual(postExif.orientation_deg, 90)
        XCTAssertEqual(postExif.iso, 0.0)
        XCTAssertEqual(postExif.exposure_duration_ns, 0)

        // 3. Plain JPEG without an HDR gain map takes the zero-copy fast path when preserve_exif=true.
        var passthroughPtr: UnsafeMutablePointer<UInt8>?
        let passthroughLen = bytes.withUnsafeBytes { raw in
            nve_camera_apple_sanitize_photo_data(
                raw.bindMemory(to: UInt8.self).baseAddress, bytes.count, true, true, 90, &passthroughPtr
            )
        }
        defer { nve_camera_apple_free_bytes(passthroughPtr) }
        XCTAssertEqual(passthroughLen, bytes.count)
        XCTAssertEqual(Data(bytes: try XCTUnwrap(passthroughPtr), count: passthroughLen), bytes)

        // 4. JPEG with an embedded HDRGainMap: verify stripping drops the gain map while preserving EXIF,
        //    and keeping it (strip_hdr_gain_map=false) preserves the gain map even when EXIF is stripped.
        let gainJpeg = NSMutableData()
        let gainDst = try XCTUnwrap(CGImageDestinationCreateWithData(gainJpeg, "public.jpeg" as CFString, 1, nil))
        CGImageDestinationAddImage(gainDst, cgImg, props as CFDictionary)
        let gainPixels = Data(repeating: 0xC0, count: 8 * 6)
        let gainMeta = CGImageMetadataCreateMutable()
        CGImageMetadataRegisterNamespaceForPrefix(
            gainMeta, "http://ns.apple.com/HDRGainMap/1.0/" as CFString, "HDRGainMap" as CFString, nil
        )
        let verTag = try XCTUnwrap(CGImageMetadataTagCreate(
            "http://ns.apple.com/HDRGainMap/1.0/" as CFString, "HDRGainMap" as CFString,
            "HDRGainMapVersion" as CFString, .default, NSNumber(value: 131072)
        ))
        CGImageMetadataSetTagWithPath(gainMeta, nil, "HDRGainMap:HDRGainMapVersion" as CFString, verTag)
        let gainAux: [CFString: Any] = [
            kCGImageAuxiliaryDataInfoData: gainPixels as CFData,
            kCGImageAuxiliaryDataInfoDataDescription: [
                kCGImagePropertyWidth: 8,
                kCGImagePropertyHeight: 6,
                kCGImagePropertyBytesPerRow: 8,
                kCGImagePropertyPixelFormat: kCVPixelFormatType_OneComponent8,
            ] as [CFString: Any],
            kCGImageAuxiliaryDataInfoMetadata: gainMeta,
        ]
        CGImageDestinationAddAuxiliaryDataInfo(gainDst, kCGImageAuxiliaryDataTypeHDRGainMap, gainAux as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(gainDst))
        let gainBytes = gainJpeg as Data
        let gainCheckSrc = try XCTUnwrap(CGImageSourceCreateWithData(gainBytes as CFData, nil))
        XCTAssertNotNil(
            CGImageSourceCopyAuxiliaryDataInfoAtIndex(gainCheckSrc, 0, kCGImageAuxiliaryDataTypeHDRGainMap),
            "test fixture must contain an embedded HDRGainMap"
        )

        // 4a. strip_hdr_gain_map=true, preserve_exif=true -> removes HDRGainMap, preserves EXIF & orientation.
        var noGainPtr: UnsafeMutablePointer<UInt8>?
        let noGainLen = gainBytes.withUnsafeBytes { raw in
            nve_camera_apple_sanitize_photo_data(
                raw.bindMemory(to: UInt8.self).baseAddress, gainBytes.count, true, true, 95, &noGainPtr
            )
        }
        defer { nve_camera_apple_free_bytes(noGainPtr) }
        XCTAssertGreaterThan(noGainLen, 0)
        let noGainData = Data(bytes: try XCTUnwrap(noGainPtr), count: noGainLen)
        let noGainSrc = try XCTUnwrap(CGImageSourceCreateWithData(noGainData as CFData, nil))
        XCTAssertNil(
            CGImageSourceCopyAuxiliaryDataInfoAtIndex(noGainSrc, 0, kCGImageAuxiliaryDataTypeHDRGainMap),
            "HDRGainMap must be stripped when strip_hdr_gain_map=true"
        )
        var noGainExif = NveCameraApplePhotoExif()
        noGainData.withUnsafeBytes { raw in
            nve_camera_apple_extract_photo_exif(raw.bindMemory(to: UInt8.self).baseAddress, noGainData.count, &noGainExif)
        }
        XCTAssertEqual(noGainExif.orientation_deg, 90)
        XCTAssertEqual(noGainExif.iso, 400.0, accuracy: 0.5)

        // 4b. strip_hdr_gain_map=false, preserve_exif=false -> strips EXIF while preserving HDRGainMap.
        var keepGainPtr: UnsafeMutablePointer<UInt8>?
        let keepGainLen = gainBytes.withUnsafeBytes { raw in
            nve_camera_apple_sanitize_photo_data(
                raw.bindMemory(to: UInt8.self).baseAddress, gainBytes.count, false, false, 95, &keepGainPtr
            )
        }
        defer { nve_camera_apple_free_bytes(keepGainPtr) }
        XCTAssertGreaterThan(keepGainLen, 0)
        let keepGainData = Data(bytes: try XCTUnwrap(keepGainPtr), count: keepGainLen)
        let keepGainSrc = try XCTUnwrap(CGImageSourceCreateWithData(keepGainData as CFData, nil))
        XCTAssertNotNil(
            CGImageSourceCopyAuxiliaryDataInfoAtIndex(keepGainSrc, 0, kCGImageAuxiliaryDataTypeHDRGainMap),
            "HDRGainMap must survive EXIF stripping when strip_hdr_gain_map=false"
        )
        var keepGainExif = NveCameraApplePhotoExif()
        keepGainData.withUnsafeBytes { raw in
            nve_camera_apple_extract_photo_exif(raw.bindMemory(to: UInt8.self).baseAddress, keepGainData.count, &keepGainExif)
        }
        XCTAssertEqual(keepGainExif.iso, 0.0)
        XCTAssertEqual(keepGainExif.orientation_deg, 90)
    }

    func testRawPlusJpegSiblingPathResolutionAndHeifFallbackExtension() throws {
        func resolve(_ req: String?, fmt: UInt8, heif: Bool) -> (String, String) {
            var mainBuf = [CChar](repeating: 0, count: 512)
            var rawBuf = [CChar](repeating: 0, count: 512)
            if let req {
                req.withCString { cReq in
                    nve_camera_apple_resolve_photo_paths(cReq, fmt, heif, &mainBuf, mainBuf.count, &rawBuf, rawBuf.count)
                }
            } else {
                nve_camera_apple_resolve_photo_paths(nil, fmt, heif, &mainBuf, mainBuf.count, &rawBuf, rawBuf.count)
            }
            let mainStr = mainBuf.withUnsafeBufferPointer { String(cString: $0.baseAddress!) }
            let rawStr = rawBuf.withUnsafeBufferPointer { String(cString: $0.baseAddress!) }
            return (mainStr, rawStr)
        }

        // Standard .jpg input -> .jpg + .dng
        let p1 = resolve("/tmp/shot.jpg", fmt: UInt8(NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG), heif: false)
        XCTAssertEqual(p1.0, "/tmp/shot.jpg")
        XCTAssertEqual(p1.1, "/tmp/shot.dng")

        // .dng input -> distinct .jpg + .dng (never collides!)
        let p2 = resolve("/tmp/shot.dng", fmt: UInt8(NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG), heif: false)
        XCTAssertEqual(p2.0, "/tmp/shot.jpg")
        XCTAssertEqual(p2.1, "/tmp/shot.dng")
        XCTAssertNotEqual(p2.0, p2.1)

        // Extensionless input -> distinct .jpg + .dng
        let p3 = resolve("/tmp/shot", fmt: UInt8(NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG), heif: false)
        XCTAssertEqual(p3.0, "/tmp/shot.jpg")
        XCTAssertEqual(p3.1, "/tmp/shot.dng")

        // Empty path -> single shared UUID stem for RAW+JPEG
        let p4 = resolve(nil, fmt: UInt8(NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG), heif: false)
        XCTAssertTrue(p4.0.hasSuffix(".jpg"))
        XCTAssertTrue(p4.1.hasSuffix(".dng"))
        XCTAssertEqual(
            (p4.0 as NSString).deletingPathExtension,
            (p4.1 as NSString).deletingPathExtension,
            "RAW+JPEG auto-generated paths must share ONE UUID stem"
        )

        // HEIF fallback to JPEG must emit .jpg, not .heic; true HEIF emits .heic.
        let pHeifFallback = resolve(nil, fmt: UInt8(NVE_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF), heif: false)
        XCTAssertTrue(pHeifFallback.0.hasSuffix(".jpg"))
        let pHeifActual = resolve(nil, fmt: UInt8(NVE_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF), heif: true)
        XCTAssertTrue(pHeifActual.0.hasSuffix(".heic"))

        // Bare relative filename must resolve to cwd volume instead of returning false.
        var relBytes: UInt64 = 0
        XCTAssertTrue("relative_out.mp4".withCString {
            nve_camera_apple_volume_available_bytes_checked($0, &relBytes)
        })
        XCTAssertGreaterThan(relBytes, 0)
        var emptyBytes: UInt64 = 123
        XCTAssertFalse("".withCString {
            nve_camera_apple_volume_available_bytes_checked($0, &emptyBytes)
        })
        XCTAssertEqual(emptyBytes, 0)
    }

    func testApplePixelFormatRangePreservationMaxPhotoDimsAndFormatNegotiation() throws {
        // 1. Native YUV pixel format selection preserves 420v vs 420f and 10-bit HDR (never forces 420f).
        let f420v = UInt32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
        let f420f = UInt32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
        let fx420 = UInt32(kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)
        let f2vuy = UInt32(kCVPixelFormatType_422YpCbCr8)
        let fBgra = UInt32(kCVPixelFormatType_32BGRA)
        let availAll: [UInt32] = [fBgra, f420v, f420f, fx420]
        availAll.withUnsafeBufferPointer { buf in
            XCTAssertEqual(nve_camera_apple_pick_video_pixel_format(f420v, false, buf.baseAddress, buf.count), f420v)
            XCTAssertEqual(nve_camera_apple_pick_video_pixel_format(f420f, false, buf.baseAddress, buf.count), f420f)
            XCTAssertEqual(nve_camera_apple_pick_video_pixel_format(fx420, true, buf.baseAddress, buf.count), fx420)
            XCTAssertEqual(nve_camera_apple_pick_video_pixel_format(f2vuy, false, buf.baseAddress, buf.count), f420v)
        }
        let availBgraOnly: [UInt32] = [fBgra]
        availBgraOnly.withUnsafeBufferPointer { buf in
            XCTAssertEqual(nve_camera_apple_pick_video_pixel_format(f420v, false, buf.baseAddress, buf.count), fBgra)
        }

        // 2. Max photo dimensions snap to largest supported tier <= requested (or smallest if all exceed).
        let tiers: [NveHybridCameraDimensions] = [
            NveHybridCameraDimensions(width: 1920, height: 1080),
            NveHybridCameraDimensions(width: 3024, height: 2268),
            NveHybridCameraDimensions(width: 4032, height: 3024),
        ]
        tiers.withUnsafeBufferPointer { buf in
            let r1 = nve_camera_apple_resolve_max_photo_dims(
                buf.baseAddress, buf.count, true, NveHybridCameraDimensions(width: 3500, height: 2500), 0, 0
            )
            XCTAssertEqual(r1.width, 3024)
            XCTAssertEqual(r1.height, 2268)
            let r2 = nve_camera_apple_resolve_max_photo_dims(
                buf.baseAddress, buf.count, false, NveHybridCameraDimensions(width: 0, height: 0), 0, 0
            )
            XCTAssertEqual(r2.width, 4032)
            XCTAssertEqual(r2.height, 3024)
            let r3 = nve_camera_apple_resolve_max_photo_dims(
                buf.baseAddress, buf.count, true, NveHybridCameraDimensions(width: 640, height: 480), 0, 0
            )
            XCTAssertEqual(r3.width, 1920)
            XCTAssertEqual(r3.height, 1080)

            // 2b. Live capture-time photo dim validation against activeFormat + photoOutput.maxPhotoDimensions.
            let mExact = nve_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NveHybridCameraDimensions(width: 4032, height: 3024),
                NveHybridCameraDimensions(width: 3024, height: 2268)
            )
            XCTAssertEqual(mExact.width, 3024)
            XCTAssertEqual(mExact.height, 2268)

            // Smaller desired than all tiers clamps to smallest tier <= outputMax.
            let mSmall = nve_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NveHybridCameraDimensions(width: 4032, height: 3024),
                NveHybridCameraDimensions(width: 640, height: 480)
            )
            XCTAssertEqual(mSmall.width, 1920)
            XCTAssertEqual(mSmall.height, 1080)

            // Unconfigured outputMax (0x0) must return 0x0 (never exceed photoOutput.maxPhotoDimensions).
            let mZeroOut = nve_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NveHybridCameraDimensions(width: 0, height: 0),
                NveHybridCameraDimensions(width: 1920, height: 1080)
            )
            XCTAssertEqual(mZeroOut.width, 0)
            XCTAssertEqual(mZeroOut.height, 0)

            // Unspecified desiredMax (0x0) picks largest live tier <= outputMax.
            let mNoDesired = nve_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NveHybridCameraDimensions(width: 3024, height: 2268),
                NveHybridCameraDimensions(width: 0, height: 0)
            )
            XCTAssertEqual(mNoDesired.width, 3024)
            XCTAssertEqual(mNoDesired.height, 2268)

            // Non-monotonic aspect-ratio intersection (cap = min(1920,2560) x min(1440,1080) = 1920x1080).
            let mIntersect = nve_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NveHybridCameraDimensions(width: 1920, height: 1440),
                NveHybridCameraDimensions(width: 2560, height: 1080)
            )
            XCTAssertEqual(mIntersect.width, 1920)
            XCTAssertEqual(mIntersect.height, 1080)
        }
        // Nil / empty / all-zero live_supported return 0x0.
        let mNil = nve_camera_apple_match_live_photo_dims(
            nil, 0,
            NveHybridCameraDimensions(width: 1920, height: 1080),
            NveHybridCameraDimensions(width: 1920, height: 1080)
        )
        XCTAssertEqual(mNil.width, 0)
        XCTAssertEqual(mNil.height, 0)
        let allZero: [NveHybridCameraDimensions] = [NveHybridCameraDimensions(width: 0, height: 0)]
        allZero.withUnsafeBufferPointer { buf in
            let mZeroEntry = nve_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NveHybridCameraDimensions(width: 1920, height: 1080),
                NveHybridCameraDimensions(width: 1920, height: 1080)
            )
            XCTAssertEqual(mZeroEntry.width, 0)
            XCTAssertEqual(mZeroEntry.height, 0)
        }
        // Stale larger photoOutput.maxPhotoDimensions (1920x1440) after macOS format drift to 1920x1080
        // must snap to the live supported member (1920x1080) instead of crashing AVFoundation.
        let driftedDown: [NveHybridCameraDimensions] = [
            NveHybridCameraDimensions(width: 1920, height: 1080),
        ]
        driftedDown.withUnsafeBufferPointer { buf in
            let mDown = nve_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NveHybridCameraDimensions(width: 1920, height: 1440),
                NveHybridCameraDimensions(width: 1920, height: 1440)
            )
            XCTAssertEqual(mDown.width, 1920)
            XCTAssertEqual(mDown.height, 1080)
        }
        // Reverse drift (live format 1920x1440 exceeds stale photoOutput.maxPhotoDimensions 1920x1080)
        // must return 0x0 so caller leaves settings.maxPhotoDimensions unset.
        let driftedUp: [NveHybridCameraDimensions] = [
            NveHybridCameraDimensions(width: 1920, height: 1440),
        ]
        driftedUp.withUnsafeBufferPointer { buf in
            let mUp = nve_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NveHybridCameraDimensions(width: 1920, height: 1080),
                NveHybridCameraDimensions(width: 1920, height: 1080)
            )
            XCTAssertEqual(mUp.width, 0)
            XCTAssertEqual(mUp.height, 0)
        }

        // 3. Format candidate ranking prefers native YUV420 (420v/420f) > 2vuy > dmb1 and maximizes area.
        let cands: [NveCameraAppleFormatCandidate] = [
            NveCameraAppleFormatCandidate(
                video_width: 1920, video_height: 1080, photo_width: 1920, photo_height: 1080,
                min_fps: 15, max_fps: 30, fourcc: f2vuy,
                is_video_hdr: false, is_multi_cam_supported: true,
                supported_photo_dims: nil, supported_photo_dims_len: 0
            ),
            NveCameraAppleFormatCandidate(
                video_width: 1920, video_height: 1080, photo_width: 4032, photo_height: 3024,
                min_fps: 15, max_fps: 30, fourcc: f420v,
                is_video_hdr: false, is_multi_cam_supported: true,
                supported_photo_dims: nil, supported_photo_dims_len: 0
            ),
            NveCameraAppleFormatCandidate(
                video_width: 3840, video_height: 2160, photo_width: 4032, photo_height: 3024,
                min_fps: 24, max_fps: 60, fourcc: fx420,
                is_video_hdr: true, is_multi_cam_supported: false,
                supported_photo_dims: nil, supported_photo_dims_len: 0
            ),
        ]
        cands.withUnsafeBufferPointer { buf in
            // Unconstrained SDR prefers 8-bit native 420v (index 1) over 10-bit x420 (index 2) and 2vuy (index 0).
            XCTAssertEqual(
                nve_camera_apple_select_format_candidate(buf.baseAddress, buf.count, false, false, 0, nil, 0),
                1
            )
            // HDR selects 10-bit x420 4K60 (index 2).
            XCTAssertEqual(
                nve_camera_apple_select_format_candidate(buf.baseAddress, buf.count, false, true, 0, nil, 0),
                2
            )
            // Multi-cam hard filter excludes index 2 and picks native 420v (index 1) over 2vuy (index 0).
            XCTAssertEqual(
                nve_camera_apple_select_format_candidate(buf.baseAddress, buf.count, true, false, 0, nil, 0),
                1
            )
        }

        // 4. Fractional FPS clamping (29.97 UVC/Continuity camera: 30.0 -> 1001/30000, never crashes).
        var dv: Int64 = 0
        var ds: Int32 = 0
        nve_camera_apple_clamp_frame_duration(30.0, 1001, 30000, 1001, 15000, &dv, &ds)
        XCTAssertEqual(dv, 1001)
        XCTAssertEqual(ds, 30000)
        nve_camera_apple_clamp_frame_duration(12.0, 1001, 30000, 1001, 15000, &dv, &ds)
        XCTAssertEqual(dv, 1001)
        XCTAssertEqual(ds, 15000)
        nve_camera_apple_clamp_frame_duration(24.0, 1001, 30000, 1001, 15000, &dv, &ds)
        XCTAssertEqual(dv, 1)
        XCTAssertEqual(ds, 24)

        // 5. Zero max_photo_dimensions in open_session & configure_session, and quality > 100 -> InvalidArg.
        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        let badCfg = CameraSessionConfig(
            deviceId: "", position: .back, lensKind: .wide, formatId: nil, constraints: [],
            enablePhoto: true, enableVideo: true, enableAudio: false, enableFrameProcessor: false,
            targetFps: 30, zoom: 1, torch: .off, stabilization: .off, active: true,
            enableHdr: false, enableMultiCam: false,
            photoQualityPrioritization: .balanced,
            maxPhotoDimensions: CameraDimensions(width: 0, height: 1080)
        )
        var cw = WireWriter()
        try badCfg.encodeWire(into: &cw)
        let openReply = AsyncReplyBox()
        let openRc = cw.bytes.withUnsafeBufferPointer { buf in
            ops.open_session(
                ops.host_ctx, rootSurface, 901, buf.baseAddress, buf.count,
                collectAsync, Unmanaged.passUnretained(openReply).toOpaque()
            )
        }
        XCTAssertEqual(openRc, ModStatus.ok.rawValue)
        XCTAssertEqual(openReply.status, ModStatus.invalidArg.rawValue)

        let reconfReply = AsyncReplyBox()
        let reconfRc = cw.bytes.withUnsafeBufferPointer { buf in
            ops.configure_session(
                ops.host_ctx, rootSurface, 903, 1, buf.baseAddress, buf.count,
                collectAsync, Unmanaged.passUnretained(reconfReply).toOpaque()
            )
        }
        XCTAssertEqual(reconfRc, ModStatus.ok.rawValue)
        XCTAssertEqual(reconfReply.status, ModStatus.invalidArg.rawValue)

        let badPhoto = PhotoCaptureOptions(
            flash: .off, quality: 101, enableHdr: false, enableShutterSound: false,
            outputPath: nil, format: .jpeg, preserveExif: true
        )
        var pw = WireWriter()
        try badPhoto.encodeWire(into: &pw)
        let photoReply = AsyncReplyBox()
        let photoRc = pw.bytes.withUnsafeBufferPointer { buf in
            ops.take_photo(
                ops.host_ctx, rootSurface, 902, 1, buf.baseAddress, buf.count,
                collectAsync, Unmanaged.passUnretained(photoReply).toOpaque()
            )
        }
        XCTAssertEqual(photoRc, ModStatus.ok.rawValue)
        XCTAssertEqual(photoReply.status, ModStatus.invalidArg.rawValue)
    }

    func testHeadlessTakeSnapshotCapturesLatestPixelBufferAndRejectsRaw() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve-cam-snap-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        let surf = NveSurfaceToken(surface_id: 701, reload_gen: 1)
        let sid = nve_camera_apple_core_insert_headless_session(host.rawCore, surf)
        XCTAssertNotEqual(sid, 0)

        final class SnapReply: @unchecked Sendable {
            let sem = DispatchSemaphore(value: 0)
            var status: Int32 = -999
            var payload = Data()
        }
        let onDone: NveAsyncBytesDone = { ctx, _, s, ptr, len in
            guard let ctx else { return }
            let box = Unmanaged<SnapReply>.fromOpaque(ctx).takeUnretainedValue()
            box.status = s
            if let ptr, len > 0 { box.payload = Data(bytes: ptr, count: len) }
            box.sem.signal()
        }
        func invokeSnap(_ reqId: UInt64, _ opts: SnapshotOptions) throws -> SnapReply {
            var enc = WireWriter()
            try opts.encodeWire(into: &enc)
            let reply = SnapReply()
            let rc = enc.bytes.withUnsafeBufferPointer { buf in
                ops.take_snapshot(
                    ops.host_ctx, surf, reqId, sid, buf.baseAddress, buf.count, onDone,
                    Unmanaged.passUnretained(reply).toOpaque()
                )
            }
            XCTAssertEqual(rc, ModStatus.ok.rawValue)
            XCTAssertEqual(reply.sem.wait(timeout: .now() + 5), .success)
            return reply
        }

        // 1. Before first frame -> NOT_FOUND.
        let r0 = try invokeSnap(1, SnapshotOptions(quality: 0, outputPath: nil, format: .jpeg))
        XCTAssertEqual(r0.status, ModStatus.notFound.rawValue)

        // 2. RAW rejected with UNSUPPORTED.
        let rRaw = try invokeSnap(2, SnapshotOptions(quality: 85, outputPath: nil, format: .rawDng))
        XCTAssertEqual(rRaw.status, ModStatus.unsupported.rawValue)

        // 3. Emit NV12 frame -> JPEG snapshot succeeds with zero EXIF and valid SOI marker.
        let pb = try makeNv12PixelBuffer(width: 64, height: 48, luma: 180, cb: 110, cr: 145)
        XCTAssertEqual(host.emitPixelBuffer(sessionId: sid, pixelBuffer: pb, timestampNs: 55_000_000, rotationDeg: 90, mirrored: true), ModStatus.ok.rawValue)

        let jpgUrl = tmpDir.appendingPathComponent("swift_snap.jpg")
        let rOk = try invokeSnap(3, SnapshotOptions(quality: 85, outputPath: jpgUrl.path, format: .jpeg))
        XCTAssertEqual(rOk.status, ModStatus.ok.rawValue)
        var reader = WireReader([UInt8](rOk.payload))
        let photo = try CapturedPhoto.decodeWire(from: &reader)
        XCTAssertEqual(photo.filePath, jpgUrl.path)
        XCTAssertEqual(photo.width, 64)
        XCTAssertEqual(photo.height, 48)
        XCTAssertEqual(photo.orientationDeg, 90)
        XCTAssertTrue(photo.isMirrored)
        XCTAssertNil(photo.rawFilePath)
        XCTAssertEqual(photo.iso, 0)
        XCTAssertEqual(photo.exposureDurationNs, 0)
        let bytes = try Data(contentsOf: jpgUrl)
        XCTAssertGreaterThan(bytes.count, 100)
        XCTAssertEqual(bytes[0], 0xFF)
        XCTAssertEqual(bytes[1], 0xD8)

        XCTAssertEqual(ops.close_session(ops.host_ctx, surf, sid), ModStatus.ok.rawValue)
    }

    func testContinuityCameraLensProtocolParsingAndDiscovery() throws {
        // 1. Pure C device-ID suffix parsing (wide, ultrawide, raw, empty, suffix-only, unknown).
        func parse(_ s: String) -> (NveCameraAppleContinuityLens, String) {
            let bytes = Array(s.utf8)
            var baseLen = 0
            let lens = bytes.withUnsafeBufferPointer { buf in
                let ptr = buf.baseAddress.map { UnsafeRawPointer($0).assumingMemoryBound(to: CChar.self) }
                return nve_camera_apple_parse_continuity_device_id(ptr, buf.count, &baseLen)
            }
            let base = String(decoding: bytes.prefix(baseLen), as: UTF8.self)
            return (lens, base)
        }

        let wide = parse("CBDCE521-483F-48D6-9559-32A600000001#nve-lens=wide")
        XCTAssertEqual(wide.0, NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE)
        XCTAssertEqual(wide.1, "CBDCE521-483F-48D6-9559-32A600000001")

        let uw = parse("CBDCE521-483F-48D6-9559-32A600000001#nve-lens=ultrawide")
        XCTAssertEqual(uw.0, NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE)
        XCTAssertEqual(uw.1, "CBDCE521-483F-48D6-9559-32A600000001")

        let raw = parse("CBDCE521-483F-48D6-9559-32A600000001")
        XCTAssertEqual(raw.0, NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE)
        XCTAssertEqual(raw.1, "CBDCE521-483F-48D6-9559-32A600000001")

        let suffixOnly = parse("#nve-lens=wide")
        XCTAssertEqual(suffixOnly.0, NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE)
        XCTAssertEqual(suffixOnly.1, "#nve-lens=wide")

        let unknownSuffix = parse("abc#nve-lens=telephoto")
        XCTAssertEqual(unknownSuffix.0, NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE)
        XCTAssertEqual(unknownSuffix.1, "abc#nve-lens=telephoto")

        var nullBaseLen: Int = 99
        XCTAssertEqual(
            nve_camera_apple_parse_continuity_device_id(nil, 0, &nullBaseLen),
            NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE
        )
        XCTAssertEqual(nullBaseLen, 0)

        // 2. Lens resolution precedence: explicit ID suffix overrides config lens_kind.
        XCTAssertEqual(
            nve_camera_apple_resolve_continuity_lens(
                NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE, CameraLensKind.ultraWide.rawValue
            ),
            NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE
        )
        XCTAssertEqual(
            nve_camera_apple_resolve_continuity_lens(
                NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE, CameraLensKind.wide.rawValue
            ),
            NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE
        )
        XCTAssertEqual(
            nve_camera_apple_resolve_continuity_lens(
                NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE, CameraLensKind.wide.rawValue
            ),
            NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE
        )
        XCTAssertEqual(
            nve_camera_apple_resolve_continuity_lens(
                NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE, CameraLensKind.ultraWide.rawValue
            ),
            NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE
        )
        XCTAssertEqual(
            nve_camera_apple_resolve_continuity_lens(
                NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE, CameraLensKind.external.rawValue
            ),
            NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE
        )

        // 3. Invalid-arg validation on public get/set helpers.
        XCTAssertEqual(nve_camera_apple_continuity_get_lens(nil), NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE)
        XCTAssertEqual(
            "".withCString { nve_camera_apple_continuity_get_lens($0) },
            NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE
        )
        XCTAssertEqual(
            nve_camera_apple_continuity_set_lens(nil, NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE),
            ModStatus.invalidArg.rawValue
        )
        XCTAssertEqual(
            "".withCString { nve_camera_apple_continuity_set_lens($0, NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE) },
            ModStatus.invalidArg.rawValue
        )
        XCTAssertEqual(
            "some-id".withCString { nve_camera_apple_continuity_set_lens($0, NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE) },
            ModStatus.invalidArg.rawValue
        )

        // 4. Every discovered device's ID (including any Continuity Camera #nve-lens=* pairs)
        //    must resolve cleanly via list_formats, and non-Continuity devices reject #nve-lens=wide.
        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        let devBox = BytesBox()
        XCTAssertEqual(
            ops.list_devices(
                ops.host_ctx, rootSurface, collectBytes, Unmanaged.passUnretained(devBox).toOpaque()
            ),
            ModStatus.ok.rawValue
        )
        var devReader = WireReader([UInt8](devBox.data))
        let devCount = Int(try devReader.readU32())
        var devices: [CameraDeviceInfo] = []
        for _ in 0..<devCount {
            devices.append(try CameraDeviceInfo.decodeWire(from: &devReader))
        }
        for dev in devices {
            let fmtBox = BytesBox()
            let idBytes = Array(dev.id.utf8)
            let rc = idBytes.withUnsafeBufferPointer { buf in
                ops.list_formats(
                    ops.host_ctx, rootSurface, buf.baseAddress, buf.count,
                    collectBytes, Unmanaged.passUnretained(fmtBox).toOpaque()
                )
            }
            XCTAssertEqual(rc, ModStatus.ok.rawValue, "list_formats must succeed for \(dev.id)")

            if !dev.id.hasSuffix("#nve-lens=wide") && !dev.id.hasSuffix("#nve-lens=ultrawide") {
                let bogusBox = BytesBox()
                let bogusBytes = Array((dev.id + "#nve-lens=wide").utf8)
                let bogusRc = bogusBytes.withUnsafeBufferPointer { buf in
                    ops.list_formats(
                        ops.host_ctx, rootSurface, buf.baseAddress, buf.count,
                        collectBytes, Unmanaged.passUnretained(bogusBox).toOpaque()
                    )
                }
                XCTAssertEqual(
                    bogusRc, ModStatus.notFound.rawValue,
                    "non-Continuity device \(dev.id) must reject #nve-lens=wide suffix"
                )
            }
        }
        // Verify every Continuity Camera Main entry is paired with an Ultra-Wide entry.
        let wideIds = devices.filter { $0.id.hasSuffix("#nve-lens=wide") }
        let uwIds = devices.filter { $0.id.hasSuffix("#nve-lens=ultrawide") }
        XCTAssertEqual(wideIds.count, uwIds.count)
        for wDev in wideIds {
            XCTAssertEqual(wDev.lensKind, .wide)
            let base = String(wDev.id.dropLast("#nve-lens=wide".count))
            let pair = uwIds.first { $0.id == base + "#nve-lens=ultrawide" }
            XCTAssertNotNil(pair, "expected Ultra-Wide companion for \(wDev.id)")
            XCTAssertEqual(pair?.lensKind, .ultraWide)
        }

        // 5. Reject bogus `#nve-lens=wide` suffix on open_session with NOT_FOUND.
        do {
            final class RejectReply: @unchecked Sendable {
                let exp: XCTestExpectation
                var status: Int32 = -999
                init(_ exp: XCTestExpectation) { self.exp = exp }
            }
            let onReject: NveAsyncBytesDone = { ctx, _, s, _, _ in
                guard let ctx else { return }
                let box = Unmanaged<RejectReply>.fromOpaque(ctx).takeRetainedValue()
                box.status = s
                box.exp.fulfill()
            }
            let bogusCfg = CameraSessionConfig(
                deviceId: "nonexistent-uid-404#nve-lens=wide", position: .external, lensKind: .wide,
                formatId: nil, constraints: [], enablePhoto: true, enableVideo: true,
                enableAudio: false, enableFrameProcessor: false, targetFps: 30, zoom: 1,
                torch: .off, stabilization: .off, active: true, enableHdr: false,
                enableMultiCam: false, photoQualityPrioritization: .balanced, maxPhotoDimensions: nil
            )
            var bw = WireWriter()
            try bogusCfg.encodeWire(into: &bw)
            let rep = RejectReply(expectation(description: "reject_bogus_suffix"))
            let rc = bw.bytes.withUnsafeBufferPointer { buf in
                ops.open_session(
                    ops.host_ctx, rootSurface, 5000, buf.baseAddress, buf.count,
                    onReject, Unmanaged.passRetained(rep).toOpaque()
                )
            }
            XCTAssertEqual(rc, ModStatus.ok.rawValue)
            wait(for: [rep.exp], timeout: 5)
            XCTAssertEqual(rep.status, ModStatus.notFound.rawValue)
        }

        // 6. Live hardware check when a Continuity Camera is connected & authorized:
        //    open_session(Main) -> take_photo (~6.7mm) -> live configure_session(Ultra-Wide)
        //    with zero DidStopRunning transitions -> take_photo (~2.2mm) -> restore original lens.
        var perm: UInt8 = 0
        if let wDev = wideIds.first,
           ops.check_permission(ops.host_ctx, rootSurface, 0, &perm) == ModStatus.ok.rawValue,
           perm == CameraPermissionState.granted.rawValue
        {
            let baseUid = String(wDev.id.dropLast("#nve-lens=wide".count))
            let uwId = baseUid + "#nve-lens=ultrawide"
            let savedLens = baseUid.withCString { nve_camera_apple_continuity_get_lens($0) }
            defer {
                let restore = savedLens == NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE
                    ? NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE
                    : NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE
                _ = baseUid.withCString { nve_camera_apple_continuity_set_lens($0, restore) }
            }

            let eventBox = EventBox()
            host.setEventSink(NveDirectEventSink(
                sink_ctx: Unmanaged.passUnretained(eventBox).toOpaque(),
                emit_fn: captureEvent
            ))
            defer { host.setEventSink(NveDirectEventSink(sink_ctx: nil, emit_fn: nil)) }

            final class LiveReply: @unchecked Sendable {
                let exp: XCTestExpectation
                var status: Int32 = -999
                var payload = Data()
                init(_ exp: XCTestExpectation) { self.exp = exp }
            }
            let onDone: NveAsyncBytesDone = { ctx, _, s, ptr, len in
                guard let ctx else { return }
                let box = Unmanaged<LiveReply>.fromOpaque(ctx).takeRetainedValue()
                box.status = s
                if let ptr, len > 0 { box.payload = Data(bytes: ptr, count: len) }
                box.exp.fulfill()
            }

            func makeCfg(deviceId: String, lensKind: CameraLensKind) -> CameraSessionConfig {
                CameraSessionConfig(
                    deviceId: deviceId, position: .external, lensKind: lensKind,
                    formatId: nil, constraints: [],
                    enablePhoto: true, enableVideo: true, enableAudio: false,
                    enableFrameProcessor: false, targetFps: 30, zoom: 1,
                    torch: .off, stabilization: .off, active: true,
                    enableHdr: false, enableMultiCam: false,
                    photoQualityPrioritization: .quality, maxPhotoDimensions: nil
                )
            }

            var openW = WireWriter()
            try makeCfg(deviceId: wDev.id, lensKind: .wide).encodeWire(into: &openW)
            let openRep = LiveReply(expectation(description: "open_session"))
            let openRc = openW.bytes.withUnsafeBufferPointer { buf in
                ops.open_session(
                    ops.host_ctx, rootSurface, 5001, buf.baseAddress, buf.count,
                    onDone, Unmanaged.passRetained(openRep).toOpaque()
                )
            }
            XCTAssertEqual(openRc, ModStatus.ok.rawValue)
            wait(for: [openRep.exp], timeout: 10)
            XCTAssertEqual(openRep.status, ModStatus.ok.rawValue)
            var sidReader = WireReader([UInt8](openRep.payload))
            let sid = try sidReader.readU32()
            defer { _ = ops.close_session(ops.host_ctx, rootSurface, sid) }

            let tmpDir = FileManager.default.temporaryDirectory
                .appendingPathComponent("nve-cam-cc-\(UUID().uuidString)", isDirectory: true)
            try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: tmpDir) }

            func snapPhoto(_ reqId: UInt64, _ name: String) throws -> CapturedPhoto {
                let path = tmpDir.appendingPathComponent(name).path
                let opts = PhotoCaptureOptions(
                    flash: .off, quality: 85, enableHdr: false, enableShutterSound: false,
                    outputPath: path, format: .jpeg, preserveExif: true
                )
                var w = WireWriter()
                try opts.encodeWire(into: &w)
                let rep = LiveReply(expectation(description: "take_photo-\(name)"))
                let rc = w.bytes.withUnsafeBufferPointer { buf in
                    ops.take_photo(
                        ops.host_ctx, rootSurface, reqId, sid, buf.baseAddress, buf.count,
                        onDone, Unmanaged.passRetained(rep).toOpaque()
                    )
                }
                XCTAssertEqual(rc, ModStatus.ok.rawValue)
                wait(for: [rep.exp], timeout: 10)
                XCTAssertEqual(rep.status, ModStatus.ok.rawValue)
                var r = WireReader([UInt8](rep.payload))
                return try CapturedPhoto.decodeWire(from: &r)
            }

            RunLoop.main.run(until: Date().addingTimeInterval(1.0))
            let pMain = try snapPhoto(5002, "main.jpg")
            XCTAssertGreaterThan(pMain.focalLengthMm, 4.0, "Main lens must report ~6.7mm focal length, got \(pMain.focalLengthMm)")

            let readyCountBefore = eventBox.snapshot().filter { _, svc, evId, bytes in
                svc == CameraDirectConstants.serviceId
                    && evId == CameraDirectConstants.event_sessionStateChanged
                    && bytes.count == 5
                    && bytes[4] == CameraSessionState.ready.rawValue
            }.count

            var uwW = WireWriter()
            try makeCfg(deviceId: uwId, lensKind: .ultraWide).encodeWire(into: &uwW)
            let reconfRep = LiveReply(expectation(description: "configure_uw"))
            let reconfRc = uwW.bytes.withUnsafeBufferPointer { buf in
                ops.configure_session(
                    ops.host_ctx, rootSurface, 5003, sid, buf.baseAddress, buf.count,
                    onDone, Unmanaged.passRetained(reconfRep).toOpaque()
                )
            }
            XCTAssertEqual(reconfRc, ModStatus.ok.rawValue)
            wait(for: [reconfRep.exp], timeout: 10)
            XCTAssertEqual(reconfRep.status, ModStatus.ok.rawValue)
            RunLoop.main.run(until: Date().addingTimeInterval(1.0))
            let pUw = try snapPhoto(5004, "uw.jpg")
            XCTAssertGreaterThan(pUw.focalLengthMm, 0.5)
            XCTAssertLessThan(pUw.focalLengthMm, 4.0, "Ultra-Wide lens must report ~2.2mm focal length, got \(pUw.focalLengthMm)")

            let backRep = LiveReply(expectation(description: "configure_main"))
            let backRc = openW.bytes.withUnsafeBufferPointer { buf in
                ops.configure_session(
                    ops.host_ctx, rootSurface, 5005, sid, buf.baseAddress, buf.count,
                    onDone, Unmanaged.passRetained(backRep).toOpaque()
                )
            }
            XCTAssertEqual(backRc, ModStatus.ok.rawValue)
            wait(for: [backRep.exp], timeout: 10)
            XCTAssertEqual(backRep.status, ModStatus.ok.rawValue)
            RunLoop.main.run(until: Date().addingTimeInterval(1.0))
            let pBack = try snapPhoto(5006, "back_main.jpg")
            XCTAssertGreaterThan(pBack.focalLengthMm, 4.0, "Switched-back Main lens must report ~6.7mm focal length, got \(pBack.focalLengthMm)")

            let readyCountAfter = eventBox.snapshot().filter { _, svc, evId, bytes in
                svc == CameraDirectConstants.serviceId
                    && evId == CameraDirectConstants.event_sessionStateChanged
                    && bytes.count == 5
                    && bytes[4] == CameraSessionState.ready.rawValue
            }.count
            XCTAssertEqual(
                readyCountAfter, readyCountBefore,
                "live Continuity Camera lens switch must not stop/restart AVCaptureSession"
            )
        }
    }

    func testVideoEffectsProtocolAndDefaultCenterStageOff() throws {
        let host = AppleCameraHost()
        let eventBox = EventBox()
        let sink = NveDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(eventBox).toOpaque(),
            emit_fn: captureEvent
        )
        host.setEventSink(sink)
        let ops = host.opsPointer.pointee
        let rootSurface = NveSurfaceToken(surface_id: 1, reload_gen: 1)

        func queryEffects(_ sid: UInt32 = 0) throws -> CameraVideoEffectsState {
            let box = BytesBox()
            let rc = ops.get_video_effects(
                ops.host_ctx, rootSurface, sid, collectBytes, Unmanaged.passUnretained(box).toOpaque()
            )
            XCTAssertEqual(rc, ModStatus.ok.rawValue)
            var r = WireReader([UInt8](box.data))
            return try CameraVideoEffectsState.decodeWire(from: &r)
        }

        // 1. Center Stage starts OFF by default in Cooperative mode; macOS advertises in-app control.
        let initial = try queryEffects(0)
        XCTAssertFalse(initial.centerStageEnabled, "Center Stage must start OFF by default")
        #if os(macOS)
        XCTAssertTrue(initial.canControlEffectsInApp)
        XCTAssertTrue(initial.supportsSystemEffectsUi)
        XCTAssertGreaterThan(initial.portraitApertureMax, initial.portraitApertureMin)
        #endif

        // 2. Toggle Center Stage ON -> verify state & VIDEO_EFFECTS_CHANGED event -> restore OFF.
        XCTAssertEqual(
            ops.set_video_effect_enabled(
                ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.centerStage.rawValue, 1
            ),
            ModStatus.ok.rawValue
        )
        let csOn = try queryEffects(0)
        XCTAssertTrue(csOn.centerStageEnabled)
        XCTAssertEqual(
            ops.set_video_effect_enabled(
                ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.centerStage.rawValue, 0
            ),
            ModStatus.ok.rawValue
        )
        let csOff = try queryEffects(0)
        XCTAssertFalse(csOff.centerStageEnabled)
        let fxEvents = eventBox.snapshot().filter { _, svc, evId, _ in
            svc == CameraDirectConstants.serviceId && evId == CameraDirectConstants.event_videoEffectsChanged
        }
        XCTAssertGreaterThanOrEqual(fxEvents.count, 2, "toggling Center Stage must emit video_effects_changed")

        // 3. macOS Control Center effects (Portrait, Studio Light, BG Replacement, Reactions, Gestures)
        //    plus intensity & URL controls round-trip cleanly and restore original state.
        #if os(macOS)
        defer {
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.centerStage.rawValue, initial.centerStageEnabled ? 1 : 0)
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.portrait.rawValue, initial.portraitEnabled ? 1 : 0)
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.studioLight.rawValue, initial.studioLightEnabled ? 1 : 0)
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.backgroundReplacement.rawValue, initial.backgroundReplacementEnabled ? 1 : 0)
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.reactions.rawValue, initial.reactionsEnabled ? 1 : 0)
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.reactionGestures.rawValue, initial.reactionGesturesEnabled ? 1 : 0)
            _ = ops.set_video_effect_intensity(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.portrait.rawValue, initial.portraitAperture)
            _ = ops.set_video_effect_intensity(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.studioLight.rawValue, initial.studioLightIntensity)
            if initial.backgroundReplacementUrl.isEmpty {
                _ = ops.set_background_replacement_url(ops.host_ctx, rootSurface, 0, nil, 0)
            } else {
                let restoreBytes = Array(initial.backgroundReplacementUrl.utf8)
                restoreBytes.withUnsafeBufferPointer { buf in
                    _ = ops.set_background_replacement_url(ops.host_ctx, rootSurface, 0, buf.baseAddress, buf.count)
                }
            }
        }
        for kind in [
            CameraVideoEffectKind.portrait,
            .studioLight,
            .backgroundReplacement,
            .reactions,
            .reactionGestures,
        ] {
            XCTAssertEqual(
                ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, kind.rawValue, 1),
                ModStatus.ok.rawValue,
                "macOS in-app toggle must succeed for \(kind)"
            )
        }
        XCTAssertEqual(
            ops.set_video_effect_intensity(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.portrait.rawValue, 2.8),
            ModStatus.ok.rawValue
        )
        XCTAssertEqual(
            ops.set_video_effect_intensity(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.studioLight.rawValue, 0.75),
            ModStatus.ok.rawValue
        )
        let darkBg = "file:///System/Library/PrivateFrameworks/Portrait.framework/Versions/A/Resources/backgrounds/gradient/9_dark.png"
        let darkBgBytes = Array(darkBg.utf8)
        let bgSetRc = darkBgBytes.withUnsafeBufferPointer { buf in
            ops.set_background_replacement_url(ops.host_ctx, rootSurface, 0, buf.baseAddress, buf.count)
        }
        XCTAssertEqual(bgSetRc, ModStatus.ok.rawValue)
        let afterAll = try queryEffects(0)
        XCTAssertTrue(afterAll.backgroundReplacementEnabled)
        XCTAssertTrue(afterAll.reactionsEnabled)
        XCTAssertTrue(afterAll.reactionGesturesEnabled)
        XCTAssertGreaterThanOrEqual(afterAll.portraitAperture, afterAll.portraitApertureMin)
        XCTAssertLessThanOrEqual(afterAll.portraitAperture, afterAll.portraitApertureMax)
        XCTAssertGreaterThanOrEqual(afterAll.studioLightIntensity, 0.0)
        XCTAssertLessThanOrEqual(afterAll.studioLightIntensity, 1.0)
        XCTAssertEqual(
            ops.set_background_replacement_url(ops.host_ctx, rootSurface, 0, nil, 0),
            ModStatus.ok.rawValue
        )
        #endif

        // 4. Negative & edge-case guards: invalid enums, NaN/Inf, unknown sessions, invalid URLs, KVO teardown.
        let unknownBox = BytesBox()
        XCTAssertEqual(
            ops.get_video_effects(ops.host_ctx, rootSurface, 9999, collectBytes, Unmanaged.passUnretained(unknownBox).toOpaque()),
            ModStatus.notFound.rawValue
        )
        XCTAssertEqual(ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, 99, 1), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.set_video_effect_intensity(ops.host_ctx, rootSurface, 0, 99, 0.5), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(
            ops.set_video_effect_intensity(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.centerStage.rawValue, 0.5),
            ModStatus.unsupported.rawValue
        )
        XCTAssertEqual(
            ops.set_video_effect_intensity(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.portrait.rawValue, .nan),
            ModStatus.invalidArg.rawValue
        )
        XCTAssertEqual(
            ops.set_video_effect_intensity(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.portrait.rawValue, .infinity),
            ModStatus.invalidArg.rawValue
        )
        XCTAssertEqual(
            ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 9999, CameraVideoEffectKind.centerStage.rawValue, 1),
            ModStatus.notFound.rawValue
        )
        XCTAssertEqual(ops.set_background_replacement_url(ops.host_ctx, rootSurface, 0, nil, 5), ModStatus.invalidArg.rawValue)
        #if os(macOS)
        for badUrl in ["https://example.com/bg.png", "javascript:alert(1)", "data:image/png;base64,AA==", "file://remote-host/bg.png", "relative/bg.png", "/tmp/a\0b.png"] {
            let bytes = Array(badUrl.utf8)
            let rc = bytes.withUnsafeBufferPointer { buf in
                ops.set_background_replacement_url(ops.host_ctx, rootSurface, 0, buf.baseAddress, buf.count)
            }
            XCTAssertEqual(rc, ModStatus.invalidArg.rawValue, "bad URL must be rejected: \(badUrl)")
        }
        #endif
        XCTAssertEqual(ops.perform_reaction(ops.host_ctx, rootSurface, 0, CameraReactionKind.heart.rawValue), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(ops.perform_reaction(ops.host_ctx, rootSurface, 1, 99), ModStatus.invalidArg.rawValue)

        // KVO teardown safety: destroying a second host must cleanly uninstall observers and never fire into a dead sink.
        do {
            let tempEvents = EventBox()
            do {
                let tempHost = AppleCameraHost()
                tempHost.setEventSink(NveDirectEventSink(
                    sink_ctx: Unmanaged.passUnretained(tempEvents).toOpaque(),
                    emit_fn: captureEvent
                ))
            }
            let countAfterDestroy = tempEvents.snapshot().count
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.centerStage.rawValue, 1)
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.centerStage.rawValue, 0)
            XCTAssertEqual(tempEvents.snapshot().count, countAfterDestroy, "destroyed host KVO observer must never emit")
        }
    }
}
