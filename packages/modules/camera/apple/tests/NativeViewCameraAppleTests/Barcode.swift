import CameraHybridAbi
import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewCameraAppleCore
import NativeViewHost
import XCTest

final class BarcodeTests: XCTestCase {
    func testAllBarcodeFormatsSupportedByAvFoundationMapping() {
        let formats: [UInt8] = [
            UInt8(NV_HYBRID_BARCODE_FORMAT_QR),
            UInt8(NV_HYBRID_BARCODE_FORMAT_AZTEC),
            UInt8(NV_HYBRID_BARCODE_FORMAT_DATA_MATRIX),
            UInt8(NV_HYBRID_BARCODE_FORMAT_EAN13),
            UInt8(NV_HYBRID_BARCODE_FORMAT_EAN8),
            UInt8(NV_HYBRID_BARCODE_FORMAT_UPC_A),
            UInt8(NV_HYBRID_BARCODE_FORMAT_UPC_E),
            UInt8(NV_HYBRID_BARCODE_FORMAT_CODE128),
            UInt8(NV_HYBRID_BARCODE_FORMAT_CODE39),
            UInt8(NV_HYBRID_BARCODE_FORMAT_PDF417),
        ]
        for fmt in formats {
            XCTAssertTrue(nv_camera_apple_barcode_format_supported(fmt), "format \(fmt) should map to AVMetadataObjectType")
        }
        XCTAssertFalse(nv_camera_apple_barcode_format_supported(99))
    }

    func testBarcodeScanConfigWireRoundTrip() throws {
        let cfg = CameraSessionConfig(
            deviceId: "back-wide",
            active: true,
            barcodeScan: BarcodeScanConfig(
                enabled: true,
                formats: [.qr, .code128, .ean13],
                throttleMs: 300
            )
        )
        var w = WireWriter()
        try cfg.encodeWire(into: &w)
        var r = WireReader(w.bytes)
        let decoded = try CameraSessionConfig.decodeWire(from: &r)
        XCTAssertEqual(decoded, cfg)
        XCTAssertTrue(decoded.barcodeScan.enabled)
        XCTAssertEqual(decoded.barcodeScan.formats, [.qr, .code128, .ean13])
        XCTAssertEqual(decoded.barcodeScan.throttleMs, 300)
    }

    func testHeadlessBarcodeFilteringThrottlingAndDirectEventDelivery() throws {
        let host = AppleCameraHost()
        let surface = NvSurfaceToken(surface_id: 42, reload_gen: 3)
        let evBox = CameraTestEventBox()
        host.setEventSink(NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(evBox).toOpaque(),
            emit_fn: cameraTestCaptureEvent
        ))
        defer { host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil)) }

        let sid = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
        XCTAssertGreaterThan(sid, 0)

        // Allow only QR (bit 0) with 250 ms throttle.
        let qrMask: UInt32 = 1 << UInt32(NV_HYBRID_BARCODE_FORMAT_QR)
        XCTAssertEqual(
            nv_camera_apple_core_configure_headless_barcode(host.rawCore, sid, true, qrMask, 250),
            ModStatus.ok.rawValue
        )

        let url = "nv://pair?host=192.168.1.5&quic=8091&wss=8092&token=abc"
        // First QR emission succeeds.
        XCTAssertTrue(nv_camera_apple_core_emit_barcode_for_test(
            host.rawCore, sid, UInt8(NV_HYBRID_BARCODE_FORMAT_QR), url, 0.1, 0.2, 0.5, 0.4, 1000
        ))
        // Duplicate within 250ms is throttled.
        XCTAssertFalse(nv_camera_apple_core_emit_barcode_for_test(
            host.rawCore, sid, UInt8(NV_HYBRID_BARCODE_FORMAT_QR), url, 0.1, 0.2, 0.5, 0.4, 1200
        ))
        // Disallowed format (EAN-13) is filtered out.
        XCTAssertFalse(nv_camera_apple_core_emit_barcode_for_test(
            host.rawCore, sid, UInt8(NV_HYBRID_BARCODE_FORMAT_EAN13), "1234567890128", 0.0, 0.0, 0.5, 0.5, 1300
        ))
        // After 250ms window, QR emits again with clamped coordinates.
        XCTAssertTrue(nv_camera_apple_core_emit_barcode_for_test(
            host.rawCore, sid, UInt8(NV_HYBRID_BARCODE_FORMAT_QR), url, -0.2, 0.5, 1.5, 0.8, 1250
        ))

        let barcodeEvents = evBox.snapshot().filter { $0.2 == CameraDirectConstants.event_barcodeDetected }
        XCTAssertEqual(barcodeEvents.count, 2)

        var r0 = WireReader(barcodeEvents[0].3)
        let d0 = try BarcodeDetected.decodeWire(from: &r0)
        XCTAssertEqual(d0.sessionId, sid)
        XCTAssertEqual(d0.format, BarcodeFormat.qr)
        XCTAssertEqual(d0.value, url)
        XCTAssertEqual(d0.x, 0.1, accuracy: 1e-5)
        XCTAssertEqual(d0.y, 0.2, accuracy: 1e-5)
        XCTAssertEqual(d0.width, 0.5, accuracy: 1e-5)
        XCTAssertEqual(d0.height, 0.4, accuracy: 1e-5)
        XCTAssertEqual(barcodeEvents[0].0.surface_id, surface.surface_id)
        XCTAssertEqual(barcodeEvents[0].0.reload_gen, surface.reload_gen)

        var r1 = WireReader(barcodeEvents[1].3)
        let d1 = try BarcodeDetected.decodeWire(from: &r1)
        XCTAssertEqual(d1.x, 0.0, accuracy: 1e-5)
        XCTAssertEqual(d1.y, 0.5, accuracy: 1e-5)
        XCTAssertEqual(d1.width, 1.0, accuracy: 1e-5)
        XCTAssertEqual(d1.height, 0.5, accuracy: 1e-5)
    }

    func testClosingSessionFromBarcodeDetectedCallbackDoesNotDeadlock() {
        final class ReentrantCloseCtx {
            let host: AppleCameraHost
            let surface: NvSurfaceToken
            var sessionId: UInt32 = 0
            var closeStatus: Int32 = -99
            init(host: AppleCameraHost, surface: NvSurfaceToken) {
                self.host = host
                self.surface = surface
            }
        }
        let host = AppleCameraHost()
        let surface = NvSurfaceToken(surface_id: 77, reload_gen: 1)
        let ctx = ReentrantCloseCtx(host: host, surface: surface)
        let sid = nv_camera_apple_core_insert_headless_session(host.rawCore, surface)
        XCTAssertGreaterThan(sid, 0)
        ctx.sessionId = sid
        XCTAssertEqual(
            nv_camera_apple_core_configure_headless_barcode(host.rawCore, sid, true, 0, 100),
            ModStatus.ok.rawValue
        )

        let cb: @convention(c) (
            UnsafeMutableRawPointer?, NvSurfaceToken, NvHostServiceId, UInt32, UInt32,
            UnsafePointer<UInt8>?, Int
        ) -> Int32 = { rawCtx, _, _, eventId, _, _, _ in
            guard let rawCtx, eventId == CameraDirectConstants.event_barcodeDetected else {
                return ModStatus.ok.rawValue
            }
            let c = Unmanaged<ReentrantCloseCtx>.fromOpaque(rawCtx).takeUnretainedValue()
            if let ops = nv_camera_apple_core_host_ops(c.host.rawCore) {
                c.closeStatus = ops.pointee.close_session(ops.pointee.host_ctx, c.surface, c.sessionId)
            }
            return ModStatus.ok.rawValue
        }
        host.setEventSink(NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(ctx).toOpaque(),
            emit_fn: cb
        ))
        defer { host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil)) }

        XCTAssertTrue(nv_camera_apple_core_emit_barcode_for_test(
            host.rawCore, sid, UInt8(NV_HYBRID_BARCODE_FORMAT_QR), "close-me", 0.1, 0.1, 0.2, 0.2, 500
        ))
        XCTAssertEqual(ctx.closeStatus, ModStatus.ok.rawValue)
    }
}
