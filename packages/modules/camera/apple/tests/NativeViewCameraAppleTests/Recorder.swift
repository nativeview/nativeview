import AVFoundation
import CameraHybridAbi
import CNvAbi
import CoreVideo
import Foundation
import NativeViewCameraApple
import NativeViewCameraAppleCore
import NativeViewHost
import XCTest

final class NativeViewCameraAppleRecorderTests: XCTestCase {
    func testAVAssetWriterPauseResumeAdjustsPtsAndCancelDeletesPartialFile() async throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-cam-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let outUrl = tmpDir.appendingPathComponent("pause_resume.mp4")
        var status: Int32 = -1
        let rec = try XCTUnwrap(
            outUrl.path.withCString { cPath in
                nv_camera_apple_recorder_start(cPath, 320, 240, 1_500_000, false, &status)
            }
        )
        XCTAssertEqual(status, ModStatus.ok.rawValue)

        let stepNs: Int64 = 33_333_333 // 30 fps
        var ptsNs: Int64 = 0
        for i in 0..<10 {
            let pb = try cameraTestMakeNv12PixelBuffer(width: 320, height: 240, luma: UInt8(60 + i * 10), cb: 128, cr: 128)
            XCTAssertEqual(
                nv_camera_apple_recorder_append_video_pb(rec, Unmanaged.passUnretained(pb).toOpaque(), ptsNs),
                ModStatus.ok.rawValue
            )
            ptsNs += stepNs
        }

        // Pause, feed 3 dropped frames across a 500ms pause gap, then resume and feed 10 more frames.
        XCTAssertEqual(nv_camera_apple_recorder_pause(rec), ModStatus.ok.rawValue)
        for _ in 0..<3 {
            let droppedPb = try cameraTestMakeNv12PixelBuffer(width: 320, height: 240, luma: 20, cb: 128, cr: 128)
            XCTAssertEqual(
                nv_camera_apple_recorder_append_video_pb(rec, Unmanaged.passUnretained(droppedPb).toOpaque(), ptsNs),
                ModStatus.ok.rawValue
            )
            ptsNs += stepNs
        }
        ptsNs += 500_000_000 // Advance clock by 500 ms across pause gap!
        XCTAssertEqual(nv_camera_apple_recorder_resume(rec), ModStatus.ok.rawValue)

        for i in 0..<10 {
            let pb = try cameraTestMakeNv12PixelBuffer(width: 320, height: 240, luma: UInt8(160 + i * 5), cb: 110, cr: 140)
            XCTAssertEqual(
                nv_camera_apple_recorder_append_video_pb(rec, Unmanaged.passUnretained(pb).toOpaque(), ptsNs),
                ModStatus.ok.rawValue
            )
            ptsNs += stepNs
        }

        var durMs: UInt64 = 0
        var bytesWritten: UInt64 = 0
        var outW: UInt32 = 0
        var outH: UInt32 = 0
        XCTAssertEqual(
            nv_camera_apple_recorder_stop(rec, &durMs, &bytesWritten, &outW, &outH),
            ModStatus.ok.rawValue
        )
        nv_camera_apple_recorder_destroy(rec)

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
                nv_camera_apple_recorder_start(cPath, 320, 240, 1_000_000, false, &cancelSt)
            }
        )
        XCTAssertEqual(cancelSt, ModStatus.ok.rawValue)
        let pb0 = try cameraTestMakeNv12PixelBuffer(width: 320, height: 240, luma: 128, cb: 128, cr: 128)
        XCTAssertEqual(
            nv_camera_apple_recorder_append_video_pb(cancelRec, Unmanaged.passUnretained(pb0).toOpaque(), 0),
            ModStatus.ok.rawValue
        )
        XCTAssertEqual(nv_camera_apple_recorder_cancel(cancelRec), ModStatus.ok.rawValue)
        nv_camera_apple_recorder_destroy(cancelRec)
        XCTAssertFalse(
            FileManager.default.fileExists(atPath: cancelUrl.path),
            "cancel_recording must delete partial output file"
        )
    }

    func testStopRecordingBeforeFirstFrameAndEdgeStates() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-cam-edge-swift-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        // 1. Standalone recorder: stop before first frame completes cleanly with 0 bytes & no deadlock.
        let zeroUrl = tmpDir.appendingPathComponent("zero_frame.mp4")
        var st: Int32 = -1
        let zeroRec = try XCTUnwrap(
            zeroUrl.path.withCString { cPath in
                nv_camera_apple_recorder_start(cPath, 320, 240, 1_000_000, false, &st)
            }
        )
        XCTAssertEqual(st, ModStatus.ok.rawValue)
        var durMs: UInt64 = 99
        var bytesWritten: UInt64 = 99
        var w: UInt32 = 0
        var h: UInt32 = 0
        XCTAssertEqual(nv_camera_apple_recorder_stop(zeroRec, &durMs, &bytesWritten, &w, &h), ModStatus.ok.rawValue)
        nv_camera_apple_recorder_destroy(zeroRec)
        XCTAssertEqual(durMs, 0)
        XCTAssertEqual(bytesWritten, 0)
        XCTAssertFalse(FileManager.default.fileExists(atPath: zeroUrl.path))

        // 2. Headless session via NvModCameraHostOps: start_recording -> stop_recording before first frame.
        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        let surf = NvSurfaceToken(surface_id: 501, reload_gen: 1)
        let sid = nv_camera_apple_core_insert_headless_session(host.rawCore, surf)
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
        let startDone: NvAsyncBytesDone = { ctx, _, s, _, _ in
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
        let pb = try cameraTestMakeNv12PixelBuffer(width: 320, height: 240, luma: 120, cb: 128, cr: 128)
        let edgeRec = try XCTUnwrap(
            edgeUrl.path.withCString { cPath in
                nv_camera_apple_recorder_start(cPath, 320, 240, 1_000_000, false, &st)
            }
        )
        XCTAssertEqual(nv_camera_apple_recorder_pause(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(nv_camera_apple_recorder_pause(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(
            nv_camera_apple_recorder_append_video_pb(edgeRec, Unmanaged.passUnretained(pb).toOpaque(), 0),
            ModStatus.ok.rawValue
        )
        XCTAssertEqual(nv_camera_apple_recorder_resume(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(nv_camera_apple_recorder_resume(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(
            nv_camera_apple_recorder_append_video_pb(edgeRec, Unmanaged.passUnretained(pb).toOpaque(), 100_000_000),
            ModStatus.ok.rawValue
        )
        XCTAssertEqual(nv_camera_apple_recorder_pause(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(nv_camera_apple_recorder_cancel(edgeRec), ModStatus.ok.rawValue)
        XCTAssertEqual(nv_camera_apple_recorder_pause(edgeRec), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(nv_camera_apple_recorder_resume(edgeRec), ModStatus.invalidArg.rawValue)
        nv_camera_apple_recorder_destroy(edgeRec)
        XCTAssertFalse(FileManager.default.fileExists(atPath: edgeUrl.path))
    }

    func testConcurrentAppendVsStopAndCancelStress() throws {
        struct SendableStressBox: @unchecked Sendable {
            let rec: OpaquePointer
            let pb: UnsafeMutableRawPointer
        }
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-cam-stress-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let pb = try cameraTestMakeNv12PixelBuffer(width: 160, height: 120, luma: 128, cb: 128, cr: 128)
        let rawPb = Unmanaged.passUnretained(pb).toOpaque()
        let q = DispatchQueue(label: "nv.test.camera.stress", attributes: .concurrent)

        for iter in 0..<12 {
            let outUrl = tmpDir.appendingPathComponent("stress_\(iter).mp4")
            var st: Int32 = -1
            let rec = try XCTUnwrap(
                outUrl.path.withCString { cPath in
                    nv_camera_apple_recorder_start(cPath, 160, 120, 800_000, false, &st)
                }
            )
            XCTAssertEqual(st, ModStatus.ok.rawValue)
            let box = SendableStressBox(rec: rec, pb: rawPb)

            let group = DispatchGroup()
            group.enter()
            q.async {
                for f in 0..<20 {
                    _ = nv_camera_apple_recorder_append_video_pb(box.rec, box.pb, Int64(f) * 33_333_333)
                    if f == 4 { _ = nv_camera_apple_recorder_pause(box.rec) }
                    if f == 8 { _ = nv_camera_apple_recorder_resume(box.rec) }
                }
                group.leave()
            }
            group.enter()
            q.async {
                if iter % 2 == 0 {
                    var d: UInt64 = 0, b: UInt64 = 0, w: UInt32 = 0, h: UInt32 = 0
                    _ = nv_camera_apple_recorder_stop(box.rec, &d, &b, &w, &h)
                } else {
                    _ = nv_camera_apple_recorder_cancel(box.rec)
                }
                group.leave()
            }
            XCTAssertEqual(group.wait(timeout: .now() + 10), .success)
            nv_camera_apple_recorder_destroy(rec)
        }
    }

    func testVolumeCapacityAndDiskFullAutoStop() async throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-cam-disk-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        var checkedAvail: UInt64 = 0
        let okValid = tmpDir.path.withCString { cPath in
            nv_camera_apple_volume_available_bytes_checked(cPath, &checkedAvail)
        }
        XCTAssertTrue(okValid, "checked volume query must succeed on temp directory")
        XCTAssertGreaterThan(checkedAvail, 1024 * 1024, "temp volume must report positive available capacity")

        // Error sentinel must be distinct from 0 bytes free.
        var errOut: UInt64 = 12345
        XCTAssertFalse(nv_camera_apple_volume_available_bytes_checked(nil, &errOut))
        XCTAssertEqual(errOut, 0)
        var emptyOut: UInt64 = 12345
        XCTAssertFalse("".withCString { nv_camera_apple_volume_available_bytes_checked($0, &emptyOut) })
        XCTAssertEqual(emptyOut, 0)

        let outUrl = tmpDir.appendingPathComponent("disk_stop.mp4")
        var st: Int32 = -1
        let rec = try XCTUnwrap(
            outUrl.path.withCString { cPath in
                nv_camera_apple_recorder_start_ex(cPath, 160, 120, 800_000, false, false, &st)
            }
        )
        XCTAssertEqual(st, ModStatus.ok.rawValue)

        // Write 3 frames first so AVAssetWriter starts a session before hitting the disk threshold.
        let pb = try cameraTestMakeNv12PixelBuffer(width: 160, height: 120, luma: 128, cb: 128, cr: 128)
        let rawPb = Unmanaged.passUnretained(pb).toOpaque()
        for f in 0..<3 {
            XCTAssertEqual(
                nv_camera_apple_recorder_append_video_pb(rec, rawPb, Int64(f) * 33_333_333),
                ModStatus.ok.rawValue
            )
        }
        // Force disk-full auto-stop threshold above volume capacity.
        nv_camera_apple_recorder_set_min_disk_bytes(rec, UInt64.max)

        var sawDiskFull = false
        for f in 3..<25 {
            let rc = nv_camera_apple_recorder_append_video_pb(rec, rawPb, Int64(f) * 33_333_333)
            if rc == ModStatus.ioError.rawValue {
                sawDiskFull = true
                break
            }
        }
        XCTAssertTrue(sawDiskFull, "recorder must auto-stop with IoError once free disk drops below min_stop_bytes")

        // Calling stop after disk-full auto-finalize must succeed and yield a playable finalized MP4.
        var durMs: UInt64 = 0, bytesWritten: UInt64 = 0, outW: UInt32 = 0, outH: UInt32 = 0
        XCTAssertEqual(
            nv_camera_apple_recorder_stop(rec, &durMs, &bytesWritten, &outW, &outH),
            ModStatus.ok.rawValue
        )
        nv_camera_apple_recorder_destroy(rec)
        XCTAssertGreaterThan(bytesWritten, 0)
        let asset = AVURLAsset(url: outUrl)
        let isPlayable = try await asset.load(.isPlayable)
        XCTAssertTrue(isPlayable, "disk-full auto-finalized MP4 must be playable")
    }
}
