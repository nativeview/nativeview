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
final class CameraShowcaseControllerTests: XCTestCase {
    private let testSurface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    func testLiveAppleCameraHostHardwareDiscoveryAndErrorStatuses() throws {
        let host = AppleCameraHost()
        let client = AppleCameraOpsClient(host: host)

        let caps = try client.capabilities(surface: testSurface)
        let permVideo = try client.checkPermission(surface: testSurface, includeAudio: false)
        let permAudio = try client.checkPermission(surface: testSurface, includeAudio: true)
        XCTAssertTrue(CameraPermissionState(rawValue: permVideo.rawValue) != nil)
        XCTAssertTrue(CameraPermissionState(rawValue: permAudio.rawValue) != nil)

        let devices = try client.listDevices(surface: testSurface)
        XCTAssertEqual(caps.hasCamera, !devices.isEmpty)
        for device in devices {
            let formats = try client.listFormats(surface: testSurface, deviceId: device.id)
            XCTAssertFalse(device.id.isEmpty)
            XCTAssertFalse(device.name.isEmpty)
            for fmt in formats {
                XCTAssertGreaterThanOrEqual(fmt.maxFps, fmt.minFps)
            }
        }

        // Unknown device ID -> NOT_FOUND
        XCTAssertThrowsError(try client.listFormats(surface: testSurface, deviceId: "nonexistent-camera-id-42")) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }

        // Invalid session IDs and out-of-range arguments across live C-ABI controls.
        XCTAssertThrowsError(try client.setZoom(surface: testSurface, sessionId: 999, zoom: 2.0)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
        XCTAssertThrowsError(try client.setZoom(surface: testSurface, sessionId: 999, zoom: -1.0)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertThrowsError(try client.rampZoom(surface: testSurface, sessionId: 999, zoom: 2.0, rate: 1.0)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
        XCTAssertThrowsError(try client.rampZoom(surface: testSurface, sessionId: 999, zoom: 0.0, rate: 1.0)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertThrowsError(try client.focusPoint(surface: testSurface, sessionId: 999, x: 0.5, y: 0.5)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
        XCTAssertThrowsError(try client.focusPoint(surface: testSurface, sessionId: 999, x: 1.5, y: 0.5)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertThrowsError(try client.setTorch(surface: testSurface, sessionId: 999, mode: .off)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
        XCTAssertThrowsError(try client.setExposureBias(surface: testSurface, sessionId: 999, ev: 0.5)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
        XCTAssertThrowsError(
            try client.setWhiteBalance(surface: testSurface, sessionId: 999, mode: .manual, temperatureK: -100, tint: 0)
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertThrowsError(
            try client.setWhiteBalance(surface: testSurface, sessionId: 999, mode: .auto, temperatureK: 5500, tint: 0)
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
        XCTAssertThrowsError(
            try client.set3aLock(surface: testSurface, sessionId: 999, lockAf: true, lockAe: false, lockAwb: false)
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
        XCTAssertThrowsError(try client.closeSession(surface: testSurface, sessionId: 999)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
        XCTAssertThrowsError(try client.pauseRecording(surface: testSurface, sessionId: 999)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
        XCTAssertThrowsError(try client.resumeRecording(surface: testSurface, sessionId: 999)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }
    }

    func testPreviewContainerAttachUpdateLayoutAndDetachLifecycle() {
        let host = AppleCameraHost()
        let view = CameraPreviewContainerView(frame: NSRect(x: 0, y: 0, width: 320, height: 240))
        XCTAssertFalse(view.isAttached)

        // Detaching / syncing sessionId == 0 succeeds cleanly.
        let idleRc = view.syncPreview(
            host: host,
            sessionId: 0,
            fit: .cover,
            mirror: .auto,
            orientationLock: .auto
        )
        XCTAssertEqual(idleRc, ModStatus.ok.rawValue)
        XCTAssertFalse(view.isAttached)

        // Attaching an unknown session ID returns NOT_FOUND cleanly without crashing.
        let missingRc = view.syncPreview(
            host: host,
            sessionId: 888,
            fit: .contain,
            mirror: .never,
            orientationLock: .portrait
        )
        XCTAssertEqual(missingRc, ModStatus.notFound.rawValue)
        XCTAssertFalse(view.isAttached)

        // Insert a deterministic headless session so preview attach/update/detach run identically on headless CI.
        let sid = nv_camera_apple_core_insert_headless_session(host.rawCore, testSurface)
        XCTAssertNotEqual(sid, 0)

        let attachRc = view.syncPreview(
            host: host,
            sessionId: sid,
            fit: .cover,
            mirror: .auto,
            orientationLock: .auto
        )
        XCTAssertEqual(attachRc, ModStatus.ok.rawValue)
        XCTAssertTrue(view.isAttached)

        // Re-syncing same session updates layout in place via updatePreviewLayout.
        let updatesBefore = view.layoutUpdateCount
        let updateRc = view.syncPreview(
            host: host,
            sessionId: sid,
            fit: .contain,
            mirror: .always,
            orientationLock: .landscapeLeft
        )
        XCTAssertEqual(updateRc, ModStatus.ok.rawValue)
        XCTAssertGreaterThan(view.layoutUpdateCount, updatesBefore)

        // Resizing / layout triggers updatePreviewLayout cleanly.
        view.setFrameSize(NSSize(width: 640, height: 360))
        view.layout()
        XCTAssertGreaterThan(view.layoutUpdateCount, updatesBefore + 1)

        // Detach cleans up cleanly and is idempotent.
        view.detach()
        XCTAssertFalse(view.isAttached)
        view.detach()
        XCTAssertFalse(view.isAttached)

        let client = AppleCameraOpsClient(host: host)
        client.onSurfaceTeardown(surface: testSurface)
    }

    func testEventDecodingAllEventsAndMalformedPayloads() throws {
        // 1. deviceListChanged
        XCTAssertEqual(
            try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_deviceListChanged, payload: []),
            .deviceListChanged
        )

        // 2. sessionStateChanged
        var w = WireWriter()
        try CameraSessionStateChangedEvent(sessionId: 7, state: .active).encodeWire(into: &w)
        XCTAssertEqual(
            try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_sessionStateChanged, payload: w.bytes),
            .sessionStateChanged(CameraSessionStateChangedEvent(sessionId: 7, state: .active))
        )

        // 3. interrupted
        w = WireWriter()
        try CameraInterruptedEvent(sessionId: 7, reason: .inUseByAnotherClient).encodeWire(into: &w)
        XCTAssertEqual(
            try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_interrupted, payload: w.bytes),
            .interrupted(CameraInterruptedEvent(sessionId: 7, reason: .inUseByAnotherClient))
        )

        // 4. thermalStateChanged
        w = WireWriter()
        try CameraThermalStateChangedEvent(state: .serious).encodeWire(into: &w)
        XCTAssertEqual(
            try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_thermalStateChanged, payload: w.bytes),
            .thermalStateChanged(CameraThermalStateChangedEvent(state: .serious))
        )

        // 5. recordingProgress
        w = WireWriter()
        let prog = CameraRecordingProgressEvent(sessionId: 7, durationMs: 2500, bytesWritten: 65_536)
        try prog.encodeWire(into: &w)
        XCTAssertEqual(
            try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_recordingProgress, payload: w.bytes),
            .recordingProgress(prog)
        )

        // 6. error
        w = WireWriter()
        let errEv = CameraErrorEvent(sessionId: 7, code: CameraErrorCode.diskFull.rawValue, message: "disk full")
        try errEv.encodeWire(into: &w)
        let decodedErr = try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_error, payload: w.bytes)
        XCTAssertEqual(decodedErr, .error(errEv))
        XCTAssertTrue(decodedErr.summary.contains("DiskFull(1001)"))

        // 7. videoEffectsChanged
        w = WireWriter()
        let fx = CameraVideoEffectsChangedEvent(
            sessionId: 7,
            state: CameraVideoEffectsState(centerStageSupported: true, centerStageActive: true)
        )
        try fx.encodeWire(into: &w)
        XCTAssertEqual(
            try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_videoEffectsChanged, payload: w.bytes),
            .videoEffectsChanged(fx)
        )

        // Malformed payloads: truncated, trailing garbage, invalid enum, unknown event ID.
        XCTAssertThrowsError(
            try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_sessionStateChanged, payload: [1, 2])
        )
        XCTAssertThrowsError(
            try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_deviceListChanged, payload: [0xFF])
        )
        XCTAssertThrowsError(
            try decodeDirectCameraEvent(eventId: CameraDirectConstants.event_thermalStateChanged, payload: [99])
        )
        XCTAssertThrowsError(try decodeDirectCameraEvent(eventId: 9999, payload: [])) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.unsupported.rawValue))
        }
    }

    func testControllerStateTransitionsLiveEventsAndCleanShutdown() {
        let host = AppleCameraHost()
        let controller = CameraShowcaseController(host: host, surfaceId: 42)
        XCTAssertNotNil(controller.capabilities)
        XCTAssertFalse(controller.isShutDown)
        XCTAssertFalse(controller.isSinkInvalidated)

        // Preview presentation mode updates.
        controller.setFit(.contain)
        XCTAssertEqual(controller.fit, .contain)
        controller.setMirror(.always)
        XCTAssertEqual(controller.mirror, .always)
        controller.setOrientationLock(.landscapeRight)
        XCTAssertEqual(controller.orientationLock, .landscapeRight)

        // Without an active session, controls fail cleanly with NOT_FOUND / INVALID_ARG rather than crashing.
        controller.setZoom(2.0)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.notFound.rawValue)
        XCTAssertNotNil(controller.lastError)

        controller.setZoom(-2.0)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.invalidArg.rawValue)

        controller.setExposureBias(1.0)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.notFound.rawValue)

        controller.setTorch(.on)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.notFound.rawValue)

        controller.setWhiteBalance(mode: .manual, temperatureK: 5600, tint: 0)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.notFound.rawValue)

        controller.set3aLock(af: true, ae: true, awb: false)
        XCTAssertEqual(controller.lastStatusCode, ModStatus.notFound.rawValue)

        controller.stopSession()
        XCTAssertEqual(controller.lastStatusCode, ModStatus.notFound.rawValue)

        // Inserting a headless session on the controller's surface emits a live Direct-FFI ready event.
        let sid = nv_camera_apple_core_insert_headless_session(host.rawCore, controller.surface)
        XCTAssertNotEqual(sid, 0)
        XCTAssertTrue(controller.eventLog.contains { entry in
            entry.event == .sessionStateChanged(CameraSessionStateChangedEvent(sessionId: sid, state: .ready))
        })

        controller.clearEventLog()
        XCTAssertTrue(controller.eventLog.isEmpty)

        // Clean idempotent shutdown invalidates sink bridge and tears down the headless session cleanly.
        controller.shutdown()
        XCTAssertTrue(controller.isShutDown)
        XCTAssertTrue(controller.isSinkInvalidated)
        XCTAssertEqual(controller.sessionId, 0)

        // Headless session was torn down on shutdown -> closeSession now returns NOT_FOUND.
        XCTAssertThrowsError(try controller.opsClient.closeSession(surface: controller.surface, sessionId: sid)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }

        // Subsequent events after shutdown must not crash or mutate log.
        let sidAfter = nv_camera_apple_core_insert_headless_session(host.rawCore, controller.surface)
        XCTAssertNotEqual(sidAfter, 0)
        XCTAssertTrue(controller.eventLog.isEmpty)
        controller.opsClient.onSurfaceTeardown(surface: controller.surface)

        // Idempotent second shutdown call.
        controller.shutdown()
        XCTAssertTrue(controller.isShutDown)
    }
}
