import CameraHybridAbi
import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewCameraAppleCore
import NativeViewHost
import XCTest

final class NativeViewCameraAppleContinuityEffectsTests: XCTestCase {
    private let rootSurface = NvSurfaceToken(surface_id: 0, reload_gen: 0)

    func testContinuityCameraLensProtocolParsingAndDiscovery() throws {
        // 1. Pure C device-ID suffix parsing (wide, ultrawide, raw, empty, suffix-only, unknown).
        func parse(_ s: String) -> (NvCameraAppleContinuityLens, String) {
            let bytes = Array(s.utf8)
            var baseLen = 0
            let lens = bytes.withUnsafeBufferPointer { buf in
                let ptr = buf.baseAddress.map { UnsafeRawPointer($0).assumingMemoryBound(to: CChar.self) }
                return nv_camera_apple_parse_continuity_device_id(ptr, buf.count, &baseLen)
            }
            let base = String(decoding: bytes.prefix(baseLen), as: UTF8.self)
            return (lens, base)
        }

        let wide = parse("CBDCE521-483F-48D6-9559-32A600000001#nv-lens=wide")
        XCTAssertEqual(wide.0, NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE)
        XCTAssertEqual(wide.1, "CBDCE521-483F-48D6-9559-32A600000001")

        let uw = parse("CBDCE521-483F-48D6-9559-32A600000001#nv-lens=ultrawide")
        XCTAssertEqual(uw.0, NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE)
        XCTAssertEqual(uw.1, "CBDCE521-483F-48D6-9559-32A600000001")

        let raw = parse("CBDCE521-483F-48D6-9559-32A600000001")
        XCTAssertEqual(raw.0, NV_CAMERA_APPLE_CONTINUITY_LENS_NONE)
        XCTAssertEqual(raw.1, "CBDCE521-483F-48D6-9559-32A600000001")

        let suffixOnly = parse("#nv-lens=wide")
        XCTAssertEqual(suffixOnly.0, NV_CAMERA_APPLE_CONTINUITY_LENS_NONE)
        XCTAssertEqual(suffixOnly.1, "#nv-lens=wide")

        let unknownSuffix = parse("abc#nv-lens=telephoto")
        XCTAssertEqual(unknownSuffix.0, NV_CAMERA_APPLE_CONTINUITY_LENS_NONE)
        XCTAssertEqual(unknownSuffix.1, "abc#nv-lens=telephoto")

        var nullBaseLen: Int = 99
        XCTAssertEqual(
            nv_camera_apple_parse_continuity_device_id(nil, 0, &nullBaseLen),
            NV_CAMERA_APPLE_CONTINUITY_LENS_NONE
        )
        XCTAssertEqual(nullBaseLen, 0)

        // 2. Lens resolution precedence: explicit ID suffix overrides config lens_kind.
        XCTAssertEqual(
            nv_camera_apple_resolve_continuity_lens(
                NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE, CameraLensKind.ultraWide.rawValue
            ),
            NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE
        )
        XCTAssertEqual(
            nv_camera_apple_resolve_continuity_lens(
                NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE, CameraLensKind.wide.rawValue
            ),
            NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE
        )
        XCTAssertEqual(
            nv_camera_apple_resolve_continuity_lens(
                NV_CAMERA_APPLE_CONTINUITY_LENS_NONE, CameraLensKind.wide.rawValue
            ),
            NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE
        )
        XCTAssertEqual(
            nv_camera_apple_resolve_continuity_lens(
                NV_CAMERA_APPLE_CONTINUITY_LENS_NONE, CameraLensKind.ultraWide.rawValue
            ),
            NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE
        )
        XCTAssertEqual(
            nv_camera_apple_resolve_continuity_lens(
                NV_CAMERA_APPLE_CONTINUITY_LENS_NONE, CameraLensKind.external.rawValue
            ),
            NV_CAMERA_APPLE_CONTINUITY_LENS_NONE
        )

        // 3. Invalid-arg validation on public get/set helpers.
        XCTAssertEqual(nv_camera_apple_continuity_get_lens(nil), NV_CAMERA_APPLE_CONTINUITY_LENS_NONE)
        XCTAssertEqual(
            "".withCString { nv_camera_apple_continuity_get_lens($0) },
            NV_CAMERA_APPLE_CONTINUITY_LENS_NONE
        )
        XCTAssertEqual(
            nv_camera_apple_continuity_set_lens(nil, NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE),
            ModStatus.invalidArg.rawValue
        )
        XCTAssertEqual(
            "".withCString { nv_camera_apple_continuity_set_lens($0, NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE) },
            ModStatus.invalidArg.rawValue
        )
        XCTAssertEqual(
            "some-id".withCString { nv_camera_apple_continuity_set_lens($0, NV_CAMERA_APPLE_CONTINUITY_LENS_NONE) },
            ModStatus.invalidArg.rawValue
        )

        // 4. Every discovered device's ID (including any Continuity Camera #nv-lens=* pairs)
        //    must resolve cleanly via list_formats, and non-Continuity devices reject #nv-lens=wide.
        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        let devBox = CameraTestBytesBox()
        XCTAssertEqual(
            ops.list_devices(
                ops.host_ctx, rootSurface, cameraTestCollectBytes, Unmanaged.passUnretained(devBox).toOpaque()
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
            let fmtBox = CameraTestBytesBox()
            let idBytes = Array(dev.id.utf8)
            let rc = idBytes.withUnsafeBufferPointer { buf in
                ops.list_formats(
                    ops.host_ctx, rootSurface, buf.baseAddress, buf.count,
                    cameraTestCollectBytes, Unmanaged.passUnretained(fmtBox).toOpaque()
                )
            }
            XCTAssertEqual(rc, ModStatus.ok.rawValue, "list_formats must succeed for \(dev.id)")

            if !dev.id.hasSuffix("#nv-lens=wide") && !dev.id.hasSuffix("#nv-lens=ultrawide") {
                let bogusBox = CameraTestBytesBox()
                let bogusBytes = Array((dev.id + "#nv-lens=wide").utf8)
                let bogusRc = bogusBytes.withUnsafeBufferPointer { buf in
                    ops.list_formats(
                        ops.host_ctx, rootSurface, buf.baseAddress, buf.count,
                        cameraTestCollectBytes, Unmanaged.passUnretained(bogusBox).toOpaque()
                    )
                }
                XCTAssertEqual(
                    bogusRc, ModStatus.notFound.rawValue,
                    "non-Continuity device \(dev.id) must reject #nv-lens=wide suffix"
                )
            }
        }
        // Verify every Continuity Camera Main entry is paired with an Ultra-Wide entry.
        let wideIds = devices.filter { $0.id.hasSuffix("#nv-lens=wide") }
        let uwIds = devices.filter { $0.id.hasSuffix("#nv-lens=ultrawide") }
        XCTAssertEqual(wideIds.count, uwIds.count)
        for wDev in wideIds {
            XCTAssertEqual(wDev.lensKind, .wide)
            let base = String(wDev.id.dropLast("#nv-lens=wide".count))
            let pair = uwIds.first { $0.id == base + "#nv-lens=ultrawide" }
            XCTAssertNotNil(pair, "expected Ultra-Wide companion for \(wDev.id)")
            XCTAssertEqual(pair?.lensKind, .ultraWide)
        }

        // 5. Reject bogus `#nv-lens=wide` suffix on open_session with NOT_FOUND.
        do {
            final class RejectReply: @unchecked Sendable {
                let exp: XCTestExpectation
                var status: Int32 = -999
                init(_ exp: XCTestExpectation) { self.exp = exp }
            }
            let onReject: NvAsyncBytesDone = { ctx, _, s, _, _ in
                guard let ctx else { return }
                let box = Unmanaged<RejectReply>.fromOpaque(ctx).takeRetainedValue()
                box.status = s
                box.exp.fulfill()
            }
            let bogusCfg = CameraSessionConfig(
                deviceId: "nonexistent-uid-404#nv-lens=wide", position: .external, lensKind: .wide,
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
            let baseUid = String(wDev.id.dropLast("#nv-lens=wide".count))
            let uwId = baseUid + "#nv-lens=ultrawide"
            let savedLens = baseUid.withCString { nv_camera_apple_continuity_get_lens($0) }
            defer {
                let restore = savedLens == NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE
                    ? NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE
                    : NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE
                _ = baseUid.withCString { nv_camera_apple_continuity_set_lens($0, restore) }
            }

            let eventBox = CameraTestEventBox()
            host.setEventSink(NvDirectEventSink(
                sink_ctx: Unmanaged.passUnretained(eventBox).toOpaque(),
                emit_fn: cameraTestCaptureEvent
            ))
            defer { host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil)) }

            final class LiveReply: @unchecked Sendable {
                let exp: XCTestExpectation
                var status: Int32 = -999
                var payload = Data()
                init(_ exp: XCTestExpectation) { self.exp = exp }
            }
            let onDone: NvAsyncBytesDone = { ctx, _, s, ptr, len in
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
                .appendingPathComponent("nv-cam-cc-\(UUID().uuidString)", isDirectory: true)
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
        let eventBox = CameraTestEventBox()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(eventBox).toOpaque(),
            emit_fn: cameraTestCaptureEvent
        )
        host.setEventSink(sink)
        let ops = host.opsPointer.pointee
        let rootSurface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

        func queryEffects(_ sid: UInt32 = 0) throws -> CameraVideoEffectsState {
            let box = CameraTestBytesBox()
            let rc = ops.get_video_effects(
                ops.host_ctx, rootSurface, sid, cameraTestCollectBytes, Unmanaged.passUnretained(box).toOpaque()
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
        let unknownBox = CameraTestBytesBox()
        XCTAssertEqual(
            ops.get_video_effects(ops.host_ctx, rootSurface, 9999, cameraTestCollectBytes, Unmanaged.passUnretained(unknownBox).toOpaque()),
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
            let tempEvents = CameraTestEventBox()
            do {
                let tempHost = AppleCameraHost()
                tempHost.setEventSink(NvDirectEventSink(
                    sink_ctx: Unmanaged.passUnretained(tempEvents).toOpaque(),
                    emit_fn: cameraTestCaptureEvent
                ))
            }
            let countAfterDestroy = tempEvents.snapshot().count
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.centerStage.rawValue, 1)
            _ = ops.set_video_effect_enabled(ops.host_ctx, rootSurface, 0, CameraVideoEffectKind.centerStage.rawValue, 0)
            XCTAssertEqual(tempEvents.snapshot().count, countAfterDestroy, "destroyed host KVO observer must never emit")
        }
    }
}
