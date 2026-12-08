import AppKit
import CameraHybridAbi
import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewCameraAppleCore
import NativeViewHost
@testable import ShowcaseKit
import XCTest

@MainActor
final class ShowcaseAsyncAndLifecycleTests: XCTestCase {
    private let testSurface = NvSurfaceToken(surface_id: 11, reload_gen: 1)

    private func waitUntilPendingRequestsEmpty(
        _ controller: CameraShowcaseController,
        maxAttempts: Int = 200
    ) async {
        for _ in 0..<maxAttempts where !controller.pendingRequestIds.isEmpty {
            await Task.yield()
            try? await Task.sleep(nanoseconds: 5_000_000)
        }
        XCTAssertTrue(controller.pendingRequestIds.isEmpty)
    }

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
        XCTAssertEqual(controller.pendingRequestIds.count, 1)
        // Second startRecording AND overlapping stopRecording while start is in flight must be ignored.
        controller.startRecording()
        controller.stopRecording()
        XCTAssertFalse(controller.isStoppingRecording)
        XCTAssertEqual(controller.pendingRequestIds.count, 1)

        await waitUntilPendingRequestsEmpty(controller)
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

    func testStaleStartAndStopRecordingCompletionsAndStoppingGuard() async {
        let host = AppleCameraHost()
        let controller = CameraShowcaseController(host: host, surfaceId: 63)

        // 1. Overlapping stopRecording calls are guarded by `isStoppingRecording`.
        controller.stopRecording()
        XCTAssertTrue(controller.isStoppingRecording)
        let pendingAfterFirstStop = controller.pendingRequestIds.count
        XCTAssertEqual(pendingAfterFirstStop, 1)
        controller.stopRecording()
        XCTAssertEqual(controller.pendingRequestIds.count, 1)

        await waitUntilPendingRequestsEmpty(controller)
        XCTAssertFalse(controller.isStoppingRecording)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.notFound.rawValue)

        // 2. Stale `startRecording` completion after `stopSession` must be dismissed cleanly.
        let sid1 = nv_camera_apple_core_insert_headless_session(host.rawCore, controller.surface)
        XCTAssertNotEqual(sid1, 0)
        controller.sessionId = sid1
        controller.startRecording()
        XCTAssertTrue(controller.isStartingRecording)
        controller.stopSession()
        XCTAssertFalse(controller.isStartingRecording)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.ok.rawValue)

        await waitUntilPendingRequestsEmpty(controller)
        XCTAssertFalse(controller.isStartingRecording)
        XCTAssertFalse(controller.isRecording)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.ok.rawValue)

        // 3. Stale `stopRecording` completion after `stopSession` must be dismissed cleanly.
        let sid2 = nv_camera_apple_core_insert_headless_session(host.rawCore, controller.surface)
        XCTAssertNotEqual(sid2, 0)
        controller.sessionId = sid2
        controller.stopRecording()
        XCTAssertTrue(controller.isStoppingRecording)
        controller.stopSession()
        XCTAssertFalse(controller.isStoppingRecording)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.ok.rawValue)

        await waitUntilPendingRequestsEmpty(controller)
        XCTAssertFalse(controller.isStoppingRecording)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.ok.rawValue)

        controller.shutdown()
    }

    func testSwitchDeviceGuardsOpeningAndOverlapAndStaleCompletion() async {
        let host = AppleCameraHost()
        let controller = CameraShowcaseController(host: host, surfaceId: 64)
        let devA = CameraDeviceInfo(
            id: "fake-cam-a",
            name: "Fake Back",
            position: .back,
            lensKind: .wide,
            hasFlash: false,
            hasTorch: false,
            isMultiCam: false,
            minZoom: 1.0,
            maxZoom: 4.0,
            neutralZoom: 1.0,
            minExposureBias: -2.0,
            maxExposureBias: 2.0,
            sensorOrientationDeg: 0,
            minIso: 50,
            maxIso: 1600,
            minExposureDurationNs: 1_000_000,
            maxExposureDurationNs: 100_000_000,
            supportsManual3a: false,
            supportsWbGains: false,
            supportsRaw: false,
            virtualSwitchOverZoomFactors: []
        )
        let devB = CameraDeviceInfo(
            id: "fake-cam-b",
            name: "Fake Front",
            position: .front,
            lensKind: .wide,
            hasFlash: false,
            hasTorch: false,
            isMultiCam: false,
            minZoom: 1.0,
            maxZoom: 2.0,
            neutralZoom: 1.0,
            minExposureBias: -2.0,
            maxExposureBias: 2.0,
            sensorOrientationDeg: 0,
            minIso: 50,
            maxIso: 1600,
            minExposureDurationNs: 1_000_000,
            maxExposureDurationNs: 100_000_000,
            supportsManual3a: false,
            supportsWbGains: false,
            supportsRaw: false,
            virtualSwitchOverZoomFactors: []
        )
        controller.devices = [devA, devB]
        controller.selectedDeviceIndex = 0

        // 1. `switchDevice()` while `isOpeningSession` is true must be a no-op.
        controller.isOpeningSession = true
        controller.switchDevice()
        XCTAssertEqual(controller.selectedDeviceIndex, 0)
        XCTAssertFalse(controller.isSwitchingDevice)
        XCTAssertTrue(controller.pendingRequestIds.isEmpty)
        controller.isOpeningSession = false

        // 2. Overlapping `switchDevice()` while active switch is in flight ignores duplicate call
        //    and clears `isSwitchingDevice` when async configureSession completes (using unknown
        //    session 999 so the test never opens real AVFoundation hardware).
        controller.sessionId = 999
        controller.switchDevice()
        XCTAssertTrue(controller.isSwitchingDevice)
        XCTAssertEqual(controller.pendingRequestIds.count, 1)
        controller.switchDevice()
        XCTAssertEqual(controller.pendingRequestIds.count, 1)

        await waitUntilPendingRequestsEmpty(controller)
        XCTAssertFalse(controller.isSwitchingDevice)
        XCTAssertEqual(controller.selectedDeviceIndex, 0)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.notFound.rawValue)

        // 3. Stale `switchDevice()` completion after `stopSession` is dismissed cleanly.
        let sid2 = nv_camera_apple_core_insert_headless_session(host.rawCore, controller.surface)
        XCTAssertNotEqual(sid2, 0)
        controller.sessionId = sid2
        controller.switchDevice()
        XCTAssertTrue(controller.isSwitchingDevice)
        controller.stopSession()
        XCTAssertFalse(controller.isSwitchingDevice)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.ok.rawValue)

        await waitUntilPendingRequestsEmpty(controller)
        XCTAssertFalse(controller.isSwitchingDevice)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.ok.rawValue)

        controller.shutdown()
    }

    func testOverlappingSharedHostControllerTeardownPreservesNewerSink() {
        let sharedHost = AppleCameraHost()
        let first = CameraShowcaseController(host: sharedHost, surfaceId: 71)
        // Construct `second` BEFORE `first` shuts down (overlapping lifetimes on shared host).
        let second = CameraShowcaseController(host: sharedHost, surfaceId: 72)

        // Shutting down `first` must NOT clobber `second`'s active event sink.
        first.shutdown()

        let sid2 = nv_camera_apple_core_insert_headless_session(sharedHost.rawCore, second.surface)
        XCTAssertNotEqual(sid2, 0)
        XCTAssertTrue(second.eventLog.contains { entry in
            entry.event == .sessionStateChanged(CameraSessionStateChangedEvent(sessionId: sid2, state: .ready))
        })

        // Also verify un-shutdown `deinit` on an older overlapping controller does not clobber a newer one.
        var overlapping: CameraShowcaseController? = CameraShowcaseController(host: sharedHost, surfaceId: 73)
        let third = CameraShowcaseController(host: sharedHost, surfaceId: 74)
        overlapping = nil
        _ = overlapping

        let sid3 = nv_camera_apple_core_insert_headless_session(sharedHost.rawCore, third.surface)
        XCTAssertNotEqual(sid3, 0)
        XCTAssertTrue(third.eventLog.contains { entry in
            entry.event == .sessionStateChanged(CameraSessionStateChangedEvent(sessionId: sid3, state: .ready))
        })

        second.shutdown()
        third.shutdown()
    }
}
