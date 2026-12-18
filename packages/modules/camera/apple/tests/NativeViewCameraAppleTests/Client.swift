import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewHost
import XCTest

private final class StubCameraTransport: NvServiceTransport, @unchecked Sendable {
    var closedSessions: [UInt32] = []
    private var eventContinuation: AsyncStream<NvRawHostEvent>.Continuation?

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == CameraDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        switch methodId {
        case CameraDirectConstants.method_capabilities:
            var w = WireWriter()
            try CameraCapabilities(
                hasCamera: true,
                supportsPhoto: true,
                supportsVideoRecording: true,
                supportsTorch: true,
                supportsMultiCam: false,
                supportsHdr: true,
                supportsRaw: true,
                maxConcurrentSessions: 1
            ).encodeWire(into: &w)
            return w.bytes
        case CameraDirectConstants.method_listDevices:
            var w = WireWriter()
            w.putU32(1)
            try CameraDeviceInfo(
                id: "stub-back",
                name: "Stub Wide",
                position: .back,
                lensKind: .wide,
                hasFlash: true,
                hasTorch: true,
                minZoom: 1.0,
                maxZoom: 8.0,
                neutralZoom: 1.0
            ).encodeWire(into: &w)
            return w.bytes
        case CameraDirectConstants.method_closeSession:
            var r = WireReader(request)
            let sid = try r.readU32()
            try r.requireEnd()
            closedSessions.append(sid)
            return []
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        guard serviceId == CameraDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        switch methodId {
        case CameraDirectConstants.method_openSession:
            var r = WireReader(request)
            let cfg = try CameraSessionConfig.decodeWire(from: &r)
            try r.requireEnd()
            if cfg.deviceId == "missing" {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            var w = WireWriter()
            w.putU32(42)
            return w.bytes
        case CameraDirectConstants.method_takePhoto:
            var r = WireReader(request)
            let sid = try r.readU32()
            let _ = try PhotoCaptureOptions.decodeWire(from: &r)
            try r.requireEnd()
            guard sid == 42 else { throw DirectError.status(ModStatus.notFound.rawValue) }
            var w = WireWriter()
            try CapturedPhoto(
                filePath: "/tmp/stub_photo.jpg",
                width: 1920,
                height: 1080,
                orientationDeg: 0,
                isMirrored: false,
                timestampNs: 123_456
            ).encodeWire(into: &w)
            return w.bytes
        default:
            return try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
        }
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { cont in
            self.eventContinuation = cont
            var w = WireWriter()
            try? CameraSessionStateChangedEvent(sessionId: 42, state: .active).encodeWire(into: &w)
            cont.yield(NvRawHostEvent(
                serviceId: serviceId,
                eventId: CameraDirectConstants.event_sessionStateChanged,
                flags: 0,
                payload: w.bytes
            ))
            cont.finish()
        }
    }
}

final class CameraClientTests: XCTestCase {
    func testCameraClientOverWireTransportRoundTripsSyncAsyncEventsAndErrors() async throws {
        let tx = StubCameraTransport()
        let client = CameraClient(transport: tx)

        let caps = try client.capabilities()
        XCTAssertTrue(caps.hasCamera)
        XCTAssertTrue(caps.supportsPhoto)

        let devices = try client.listDevices()
        XCTAssertEqual(devices.count, 1)
        XCTAssertEqual(devices[0].id, "stub-back")

        let sid = try await client.openSession(config: CameraSessionConfig(
            deviceId: "stub-back",
            position: .back,
            lensKind: .wide,
            enablePhoto: true,
            active: true
        ))
        XCTAssertEqual(sid, 42)

        let photo = try await client.takePhoto(sessionId: sid, opts: PhotoCaptureOptions())
        XCTAssertEqual(photo.width, 1920)
        XCTAssertEqual(photo.height, 1080)
        XCTAssertEqual(photo.filePath, "/tmp/stub_photo.jpg")

        var seenState: CameraSessionState?
        for try await ev in client.sessionStateChanged {
            seenState = ev.state
            break
        }
        XCTAssertEqual(seenState, .active)

        do {
            _ = try await client.openSession(config: CameraSessionConfig(deviceId: "missing"))
            XCTFail("expected notFound error")
        } catch let DirectError.status(code) {
            XCTAssertEqual(code, ModStatus.notFound.rawValue)
        }

        try client.closeSession(sessionId: sid)
        XCTAssertEqual(tx.closedSessions, [42])
    }

    func testCameraClientLiveAppleCameraHostProbe() throws {
        let host = AppleCameraHost()
        let client = host.client()
        let caps = try client.capabilities()
        let devices = try client.listDevices()
        let perm = try client.checkPermission(includeAudio: false)
        // Honest hardware invariant: `hasCamera` matches whether AVFoundation reports video devices.
        XCTAssertEqual(caps.hasCamera, !devices.isEmpty)
        XCTAssertTrue([
            CameraPermissionState.notDetermined,
            .granted,
            .denied,
            .restricted,
        ].contains(perm))
    }
}
