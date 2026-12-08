import AppKit
import CameraHybridAbi
import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewCameraAppleCore
import NativeViewHost
import ShowcaseKit
import XCTest

@MainActor
final class ShowcaseAsyncAndLifecycleTests: XCTestCase {
    private let testSurface = NvSurfaceToken(surface_id: 11, reload_gen: 1)

    func testPreviewContainerWindowDetachAndReattach() {
        let host = AppleCameraHost()
        let sid = nv_camera_apple_core_insert_headless_session(host.rawCore, testSurface)
        XCTAssertNotEqual(sid, 0)

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 320, height: 240),
            styleMask: [.titled],
            backing: .buffered,
            defer: true
        )
        let view = CameraPreviewContainerView(frame: NSRect(x: 0, y: 0, width: 320, height: 240))
        window.contentView?.addSubview(view)
        XCTAssertNotNil(view.window)

        let attachRc = view.syncPreview(
            host: host,
            sessionId: sid,
            fit: .cover,
            mirror: .auto,
            orientationLock: .auto
        )
        XCTAssertEqual(attachRc, ModStatus.ok.rawValue)
        XCTAssertTrue(view.isAttached)

        // Removing from superview triggers `viewWillMove(toWindow: nil)` -> detaches live layer
        // without discarding the desired host/session binding.
        view.removeFromSuperview()
        XCTAssertNil(view.window)
        XCTAssertFalse(view.isAttached)

        // Re-adding to a window triggers `viewDidMoveToWindow()` -> automatically re-attaches.
        window.contentView?.addSubview(view)
        XCTAssertNotNil(view.window)
        XCTAssertTrue(view.isAttached)
        XCTAssertEqual(view.lastAttachStatus, ModStatus.ok.rawValue)

        // Explicit `detach()` clears desired binding so re-adding to a window stays detached.
        view.detach()
        XCTAssertFalse(view.isAttached)
        view.removeFromSuperview()
        window.contentView?.addSubview(view)
        XCTAssertFalse(view.isAttached)

        let client = AppleCameraOpsClient(host: host)
        client.onSurfaceTeardown(surface: testSurface)
    }

    func testAsyncOpsClientPipelineHeadless() async {
        let host = AppleCameraHost()
        let client = AppleCameraOpsClient(host: host)

        let invalidOpenConfig = CameraSessionConfig(
            deviceId: "",
            position: .front,
            lensKind: .wide,
            formatId: nil,
            constraints: [],
            enablePhoto: true,
            enableVideo: true,
            enableAudio: false,
            enableFrameProcessor: false,
            targetFps: 30.0,
            zoom: 1.0,
            torch: .off,
            stabilization: .auto,
            active: true,
            enableHdr: false,
            enableMultiCam: false,
            photoQualityPrioritization: .balanced,
            maxPhotoDimensions: CameraDimensions(width: 0, height: 0)
        )

        // 1. openSession invalid maxPhotoDimensions -> async INVALID_ARG via asyncBytesTrampoline.
        let openErr: Result<UInt32, DirectError> = await withCheckedContinuation { cont in
            client.openSession(surface: testSurface, requestId: 101, config: invalidOpenConfig) { result in
                cont.resume(returning: result)
            }
        }
        XCTAssertEqual(openErr, .failure(.status(ModStatus.invalidArg.rawValue)))

        // 2. Pre-cancelled openSession via ops.cancel -> async CANCELLED.
        let validConfig = CameraSessionConfig(
            deviceId: "nonexistent-device",
            position: .back,
            lensKind: .wide,
            formatId: nil,
            constraints: [],
            enablePhoto: true,
            enableVideo: true,
            enableAudio: false,
            enableFrameProcessor: false,
            targetFps: 30.0,
            zoom: 1.0,
            torch: .off,
            stabilization: .auto,
            active: true,
            enableHdr: false,
            enableMultiCam: false,
            photoQualityPrioritization: .balanced,
            maxPhotoDimensions: nil
        )
        client.cancel(surface: testSurface, requestId: 102)
        let cancelledOpen: Result<UInt32, DirectError> = await withCheckedContinuation { cont in
            client.openSession(surface: testSurface, requestId: 102, config: validConfig) { result in
                cont.resume(returning: result)
            }
        }
        XCTAssertEqual(cancelledOpen, .failure(.status(ModStatus.cancelled.rawValue)))

        // 3. configureSession on unknown session 999 -> NOT_FOUND; 0x0 maxPhotoDimensions -> INVALID_ARG.
        let configNotFound: Result<Void, DirectError> = await withCheckedContinuation { cont in
            client.configureSession(surface: testSurface, requestId: 103, sessionId: 999, config: validConfig) { res in
                cont.resume(returning: res)
            }
        }
        if case let .failure(err) = configNotFound {
            XCTAssertEqual(err, .status(ModStatus.notFound.rawValue))
        } else {
            XCTFail("Expected NOT_FOUND for configureSession on unknown session")
        }

        let configInvalid: Result<Void, DirectError> = await withCheckedContinuation { cont in
            client.configureSession(surface: testSurface, requestId: 104, sessionId: 999, config: invalidOpenConfig) { res in
                cont.resume(returning: res)
            }
        }
        if case let .failure(err) = configInvalid {
            XCTAssertEqual(err, .status(ModStatus.invalidArg.rawValue))
        } else {
            XCTFail("Expected INVALID_ARG for configureSession with 0x0 maxPhotoDimensions")
        }

        // 4. takePhoto on unknown session 999 -> NOT_FOUND; quality > 100 -> INVALID_ARG.
        let photoOpts = PhotoCaptureOptions(
            flash: .auto,
            quality: 90,
            enableHdr: false,
            enableShutterSound: false,
            outputPath: nil,
            format: .jpeg,
            preserveExif: true
        )
        let photoNotFound: Result<CapturedPhoto, DirectError> = await withCheckedContinuation { cont in
            client.takePhoto(surface: testSurface, requestId: 105, sessionId: 999, opts: photoOpts) { res in
                cont.resume(returning: res)
            }
        }
        XCTAssertEqual(photoNotFound, .failure(.status(ModStatus.notFound.rawValue)))

        let badPhotoOpts = PhotoCaptureOptions(
            flash: .auto,
            quality: 101,
            enableHdr: false,
            enableShutterSound: false,
            outputPath: nil,
            format: .jpeg,
            preserveExif: true
        )
        let photoInvalid: Result<CapturedPhoto, DirectError> = await withCheckedContinuation { cont in
            client.takePhoto(surface: testSurface, requestId: 106, sessionId: 999, opts: badPhotoOpts) { res in
                cont.resume(returning: res)
            }
        }
        XCTAssertEqual(photoInvalid, .failure(.status(ModStatus.invalidArg.rawValue)))

        // 5. takeSnapshot on unknown session 999 -> NOT_FOUND; pre-cancelled -> CANCELLED.
        let snapOpts = SnapshotOptions(quality: 0, outputPath: nil, format: .jpeg)
        let snapNotFound: Result<CapturedPhoto, DirectError> = await withCheckedContinuation { cont in
            client.takeSnapshot(surface: testSurface, requestId: 107, sessionId: 999, opts: snapOpts) { res in
                cont.resume(returning: res)
            }
        }
        XCTAssertEqual(snapNotFound, .failure(.status(ModStatus.notFound.rawValue)))

        client.cancel(surface: testSurface, requestId: 108)
        let snapCancelled: Result<CapturedPhoto, DirectError> = await withCheckedContinuation { cont in
            client.takeSnapshot(surface: testSurface, requestId: 108, sessionId: 999, opts: snapOpts) { res in
                cont.resume(returning: res)
            }
        }
        XCTAssertEqual(snapCancelled, .failure(.status(ModStatus.cancelled.rawValue)))

        // 6. startRecording on unknown session 999 -> NOT_FOUND.
        let recOpts = RecordingOptions(
            outputPath: FileManager.default.temporaryDirectory
                .appendingPathComponent("nv-test-rec-\(UUID().uuidString).mp4").path,
            enableAudio: false,
            maxDurationMs: 0,
            maxFileSizeBytes: 0,
            videoBitrateBps: 4_000_000
        )
        let startRecNotFound: Result<Void, DirectError> = await withCheckedContinuation { cont in
            client.startRecording(surface: testSurface, requestId: 109, sessionId: 999, opts: recOpts) { res in
                cont.resume(returning: res)
            }
        }
        if case let .failure(err) = startRecNotFound {
            XCTAssertEqual(err, .status(ModStatus.notFound.rawValue))
        } else {
            XCTFail("Expected NOT_FOUND for startRecording on unknown session")
        }

        // 7. stopRecording on unknown session 999 -> NOT_FOUND.
        let stopRecNotFound: Result<RecordedVideo, DirectError> = await withCheckedContinuation { cont in
            client.stopRecording(surface: testSurface, requestId: 110, sessionId: 999) { res in
                cont.resume(returning: res)
            }
        }
        XCTAssertEqual(stopRecNotFound, .failure(.status(ModStatus.notFound.rawValue)))
    }

    func testControllerAsyncActionsAndRecordingGuard() async {
        let host = AppleCameraHost()
        let controller = CameraShowcaseController(host: host, surfaceId: 55)

        // Start recording without an active session sets `isStartingRecording` and clears it on NOT_FOUND.
        controller.startRecording()
        XCTAssertTrue(controller.isStartingRecording)
        // Second call while in flight must be ignored by the guard.
        controller.startRecording()

        for _ in 0..<50 where controller.isStartingRecording {
            await Task.yield()
            try? await Task.sleep(nanoseconds: 5_000_000)
        }
        XCTAssertFalse(controller.isStartingRecording)
        XCTAssertFalse(controller.isRecording)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.notFound.rawValue)

        controller.shutdown()
    }

    func testControllerConcurrentEventEmissionAndTeardown() {
        // Concurrent event emission while shutting down and deallocating controllers must never crash.
        let stressHost = AppleCameraHost()
        let stressSurface = NvSurfaceToken(surface_id: 56, reload_gen: 1)
        final class StopBox: @unchecked Sendable {
            private let lock = NSLock()
            private var value = false
            func stop() { lock.lock(); value = true; lock.unlock() }
            var isStopped: Bool { lock.lock(); defer { lock.unlock() }; return value }
        }
        let stopBox = StopBox()
        let worker = DispatchGroup()
        worker.enter()
        DispatchQueue.global(qos: .userInitiated).async {
            while !stopBox.isStopped {
                let sid = nv_camera_apple_core_insert_headless_session(stressHost.rawCore, stressSurface)
                if sid != 0 {
                    _ = stressHost.opsPointer.pointee.close_session?(
                        stressHost.opsPointer.pointee.host_ctx,
                        stressSurface,
                        sid
                    )
                }
            }
            worker.leave()
        }

        for i in 0..<15 {
            let transient = CameraShowcaseController(host: stressHost, surfaceId: 56)
            if i % 2 == 0 {
                transient.shutdown()
            }
            // Odd iterations exercise `deinit` directly while events are concurrently firing.
        }

        stopBox.stop()
        worker.wait()
        stressHost.opsPointer.pointee.on_surface_teardown?(stressHost.opsPointer.pointee.host_ctx, stressSurface)
    }

    func testPreviewContainerOffWindowSyncDefersAttachAndPreservesBindingOnFailure() {
        let host = AppleCameraHost()
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 320, height: 240),
            styleMask: [.titled],
            backing: .buffered,
            defer: true
        )
        let view = CameraPreviewContainerView(frame: NSRect(x: 0, y: 0, width: 320, height: 240))
        window.contentView?.addSubview(view)

        // Transient attach failure for sessionId 1 (not yet created) MUST preserve desired binding.
        let failRc = view.syncPreview(
            host: host,
            sessionId: 1,
            fit: .cover,
            mirror: .auto,
            orientationLock: .auto
        )
        XCTAssertEqual(failRc, ModStatus.notFound.rawValue)
        XCTAssertFalse(view.isAttached)

        // Detach from window, create session #1, and re-attach to window -> retries preserved binding.
        view.removeFromSuperview()
        let sid1 = nv_camera_apple_core_insert_headless_session(host.rawCore, testSurface)
        XCTAssertEqual(sid1, 1)
        window.contentView?.addSubview(view)
        XCTAssertTrue(view.isAttached)
        XCTAssertEqual(view.lastAttachStatus, ModStatus.ok.rawValue)

        // While detached from window, `syncPreview` with a new session MUST NOT re-attach live layer
        // until the view moves back into a window.
        let sid2 = nv_camera_apple_core_insert_headless_session(host.rawCore, testSurface)
        XCTAssertNotEqual(sid2, 0)
        view.removeFromSuperview()
        XCTAssertFalse(view.isAttached)

        let deferredRc = view.syncPreview(
            host: host,
            sessionId: sid2,
            fit: .contain,
            mirror: .always,
            orientationLock: .portrait
        )
        XCTAssertEqual(deferredRc, ModStatus.ok.rawValue)
        XCTAssertFalse(view.isAttached)

        window.contentView?.addSubview(view)
        XCTAssertTrue(view.isAttached)
        XCTAssertEqual(view.lastAttachStatus, ModStatus.ok.rawValue)

        view.detach()
        let client = AppleCameraOpsClient(host: host)
        client.onSurfaceTeardown(surface: testSurface)
    }

    func testControllerDeinitAfterShutdownDoesNotClobberSharedHost() {
        let bridge = CameraEventSinkBridge()
        XCTAssertTrue(bridge.invalidate())
        XCTAssertFalse(bridge.invalidate())

        let sharedHost = AppleCameraHost()
        var firstController: CameraShowcaseController? = CameraShowcaseController(host: sharedHost, surfaceId: 61)
        firstController?.shutdown()

        let secondController = CameraShowcaseController(host: sharedHost, surfaceId: 62)
        // Release `firstController` so its `deinit` runs AFTER `secondController` registered its sink.
        firstController = nil

        let sid = nv_camera_apple_core_insert_headless_session(sharedHost.rawCore, secondController.surface)
        XCTAssertNotEqual(sid, 0)
        XCTAssertTrue(secondController.eventLog.contains { entry in
            entry.event == .sessionStateChanged(CameraSessionStateChangedEvent(sessionId: sid, state: .ready))
        })

        secondController.shutdown()
    }
}
