import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_camera_dart/nativeview_camera_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:test/test.dart';

typedef _CapsDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, ffi.Pointer<NvHybridCameraCapabilities>);
typedef _SetZoomDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int, double);
typedef _RampZoomDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int, double, double);
typedef _CancelZoomRampDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int);
typedef _SetManualExpDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int, double, int);
typedef _SetWbDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int, int, double, double);
typedef _Set3aLockDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int, int, int, int);

CameraSessionConfig _defaultConfig({
  String deviceId = 'mem-back-wide',
  bool active = true,
  CameraPhotoQualityPrioritization photoQualityPrioritization = CameraPhotoQualityPrioritization.balanced,
  CameraDimensions? maxPhotoDimensions,
  BarcodeScanConfig barcodeScan = const BarcodeScanConfig(enabled: false, formats: <BarcodeFormat>[], throttleMs: 0),
}) =>
    CameraSessionConfig(
      deviceId: deviceId,
      position: CameraPosition.back,
      lensKind: CameraLensKind.wide,
      formatId: null,
      constraints: const <CameraConstraint>[],
      enablePhoto: true,
      enableVideo: true,
      enableAudio: false,
      enableFrameProcessor: false,
      targetFps: 30.0,
      zoom: 1.0,
      torch: CameraTorchMode.off,
      stabilization: CameraStabilizationMode.off,
      active: active,
      enableHdr: true,
      enableMultiCam: false,
      photoQualityPrioritization: photoQualityPrioritization,
      maxPhotoDimensions: maxPhotoDimensions,
      barcodeScan: barcodeScan,
    );

void main() {
  test('single-source NvCameraPolicy and CameraErrorCode values match Rust', () {
    expect(NvCameraPolicy.cameraMinStartDiskBytes, 100 * 1024 * 1024);
    expect(NvCameraPolicy.cameraMinStopDiskBytes, 50 * 1024 * 1024);
    expect(CameraPolicyHelpers.minZoomRampRate, closeTo(0.1, 1e-6));
    expect(CameraPolicyHelpers.maxZoomRampRate, closeTo(100.0, 1e-6));
    expect(CameraPolicyHelpers.minWbTemperatureK, 2000.0);
    expect(CameraPolicyHelpers.maxWbTemperatureK, 10000.0);
    expect(CameraPolicyHelpers.maxWbTintAbs, 150.0);
    expect(CameraErrorCode.diskFull.rawValue, 1001);
    expect(CameraErrorCode.manualControlUnsupported.rawValue, 1005);
  });

  test('UnsupportedCameraAdapter reports honest defaults and unsupported status', () async {
    final host = DartCameraHost();
    final surf = nvSurfaceToken(surfaceId: 1);
    final caps = host.capabilities(surf);
    expect(caps.hasCamera, isFalse);
    expect(caps.maxConcurrentSessions, 0);
    expect(host.checkPermission(surf, true), CameraPermissionState.restricted);
    expect(await host.requestPermission(surf, false), CameraPermissionState.restricted);
    expect(host.listDevices(surf), isEmpty);
    await expectLater(
      host.openSession(surf, _defaultConfig()),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
  });

  test('InMemoryCameraAdapter supports all L4 controls, RAW+JPEG, disk-full, and surface_scoped cleanup', () async {
    final events = <(String, int, Map<String, Object?>)>[];
    final adapter = InMemoryCameraAdapter();
    final host = DartCameraHost(
      adapter: adapter,
      eventTap: (name, surfaceId, fields) => events.add((name, surfaceId, fields)),
    );

    final s1 = nvSurfaceToken(surfaceId: 10, reloadGen: 1);
    final s2 = nvSurfaceToken(surfaceId: 20, reloadGen: 1);
    final sid1 = await host.openSession(s1, _defaultConfig());
    final sid2 = await host.openSession(s2, _defaultConfig(deviceId: 'mem-front-truedepth'));
    expect(adapter.sessionCount, 2);

    // All 5 L4 controls + clamping
    host.rampZoom(s1, sid1, 25.0, 500.0);
    expect(adapter.session(sid1)!.zoom, 10.0);
    expect(adapter.session(sid1)!.zoomRampRate, 100.0);
    host.cancelZoomRamp(s1, sid1);
    expect(adapter.session(sid1)!.zoomRampRate, isNull);

    host.setManualExposure(s1, sid1, 6400.0, 2000000000);
    expect(adapter.session(sid1)!.manualIso, 3200.0);
    expect(adapter.session(sid1)!.manualExposureDurationNs, 1000000000);
    expect(adapter.session(sid1)!.lockAe, isTrue);

    host.setWhiteBalance(s1, sid1, CameraWhiteBalanceMode.manual, 15000.0, -400.0);
    expect(adapter.session(sid1)!.whiteBalanceTemperatureK, 10000.0);
    expect(adapter.session(sid1)!.whiteBalanceTint, -150.0);
    expect(adapter.session(sid1)!.lockAwb, isTrue);

    host.set3aLock(s1, sid1, true, false, false);
    expect(adapter.session(sid1)!.lockAf, isTrue);
    expect(adapter.session(sid1)!.manualIso, isNull);
    expect(adapter.session(sid1)!.whiteBalanceMode, CameraWhiteBalanceMode.auto);

    // RAW+JPEG paired path resolution + EXIF stripping flag
    final rawPlusJpeg = await host.takePhoto(
      s1,
      sid1,
      const PhotoCaptureOptions(
        flash: CameraFlashMode.auto,
        quality: 90,
        enableHdr: false,
        enableShutterSound: true,
        outputPath: '/tmp/shot_42.jpg',
        format: PhotoCaptureFormat.rawPlusJpeg,
        preserveExif: true,
      ),
    );
    expect(rawPlusJpeg.filePath, '/tmp/shot_42.jpg');
    expect(rawPlusJpeg.rawFilePath, '/tmp/shot_42.dng');
    expect(rawPlusJpeg.iso, greaterThan(0));

    final stripped = await host.takePhoto(
      s1,
      sid1,
      const PhotoCaptureOptions(
        flash: CameraFlashMode.off,
        quality: 80,
        enableHdr: false,
        enableShutterSound: false,
        outputPath: null,
        format: PhotoCaptureFormat.jpeg,
        preserveExif: false,
      ),
    );
    expect(stripped.iso, 0.0);
    expect(stripped.exposureDurationNs, 0);

    // Front device lacks RAW -> honest UNSUPPORTED
    await expectLater(
      host.takePhoto(
        s2,
        sid2,
        const PhotoCaptureOptions(
          flash: CameraFlashMode.off,
          quality: 90,
          enableHdr: false,
          enableShutterSound: false,
          outputPath: null,
          format: PhotoCaptureFormat.rawDng,
          preserveExif: true,
        ),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // Instant preview-frame snapshot (`takeSnapshot`): zero EXIF, active dimensions, RAW rejected
    expect(CameraPolicyHelpers.normalizeSnapshotQuality(0), NvCameraPolicy.cameraDefaultSnapshotQuality);
    expect(CameraPolicyHelpers.normalizeSnapshotQuality(200), 100);
    final snap = await host.takeSnapshot(
      s1,
      sid1,
      const SnapshotOptions(quality: 0, outputPath: '/tmp/snap_1.jpg', format: PhotoCaptureFormat.jpeg),
    );
    expect(snap.filePath, '/tmp/snap_1.jpg');
    expect(snap.rawFilePath, isNull);
    expect(snap.iso, 0.0);
    expect(snap.exposureDurationNs, 0);
    await expectLater(
      host.takeSnapshot(
        s1,
        sid1,
        const SnapshotOptions(quality: 85, outputPath: null, format: PhotoCaptureFormat.rawDng),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // Disk-full preflight + runtime auto-stop
    adapter.availableDiskBytes = NvCameraPolicy.cameraMinStartDiskBytes - 1;
    await expectLater(
      host.startRecording(
        s1,
        sid1,
        const RecordingOptions(
          outputPath: '/tmp/low_disk.mp4',
          enableAudio: false,
          maxDurationMs: 0,
          maxFileSizeBytes: 0,
          videoBitrateBps: 0,
        ),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.ioError.code)),
    );
    expect(
      events.any((e) => e.$1 == 'error' && e.$2 == 10 && e.$3['code'] == CameraErrorCode.diskFull.rawValue),
      isTrue,
    );

    adapter.availableDiskBytes = NvCameraPolicy.cameraMinStartDiskBytes * 4;
    await host.startRecording(
      s1,
      sid1,
      const RecordingOptions(
        outputPath: '/tmp/ok.mp4',
        enableAudio: true,
        maxDurationMs: 0,
        maxFileSizeBytes: 0,
        videoBitrateBps: 8000000,
      ),
    );
    host.pauseRecording(s1, sid1);
    expect(adapter.session(sid1)!.recordingPaused, isTrue);
    host.resumeRecording(s1, sid1);
    expect(adapter.session(sid1)!.recordingPaused, isFalse);
    final video = await host.stopRecording(s1, sid1);
    expect(video.filePath, '/tmp/ok.mp4');
    expect(video.hasAudio, isTrue);

    // Cross-surface ownership isolation: s2 cannot control or close s1's session
    expect(
      () => host.setZoom(s2, sid1, 2.0),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.notFound.code)),
    );
    expect(
      () => host.closeSession(s2, sid1),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.notFound.code)),
    );

    // Surface-scoped teardown closes only s1's session
    host.onSurfaceTeardown(s1);
    expect(adapter.session(sid1), isNull);
    expect(adapter.session(sid2), isNotNull);
    expect(adapter.sessionCount, 1);
  });

  test('InMemoryCameraAdapter enforces audioPermission and negotiates format constraints', () async {
    final adapter = InMemoryCameraAdapter(
      cameraPermission: CameraPermissionState.granted,
      audioPermission: CameraPermissionState.denied,
    );
    final host = DartCameraHost(adapter: adapter);
    final surf = nvSurfaceToken(surfaceId: 55, reloadGen: 1);

    await expectLater(
      host.openSession(
        surf,
        const CameraSessionConfig(
          deviceId: 'mem-back-wide',
          position: CameraPosition.back,
          lensKind: CameraLensKind.wide,
          formatId: null,
          constraints: <CameraConstraint>[],
          enablePhoto: true,
          enableVideo: true,
          enableAudio: true,
          enableFrameProcessor: false,
          targetFps: 30,
          zoom: 1,
          torch: CameraTorchMode.off,
          stabilization: CameraStabilizationMode.off,
          active: true,
          enableHdr: false,
          enableMultiCam: false,
          photoQualityPrioritization: CameraPhotoQualityPrioritization.balanced,
          maxPhotoDimensions: null,
          barcodeScan: BarcodeScanConfig(enabled: false, formats: <BarcodeFormat>[], throttleMs: 0),
        ),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.permissionDenied.code)),
    );

    final sid = await host.openSession(
      surf,
      const CameraSessionConfig(
        deviceId: 'mem-back-wide',
        position: CameraPosition.back,
        lensKind: CameraLensKind.wide,
        formatId: null,
        constraints: <CameraConstraint>[
          CameraConstraint(
            kind: CameraConstraintKind.videoResolution,
            targetWidth: 3840,
            targetHeight: 2160,
            targetFps: 0,
            targetBool: false,
            stabilization: CameraStabilizationMode.off,
          ),
        ],
        enablePhoto: true,
        enableVideo: true,
        enableAudio: false,
        enableFrameProcessor: false,
        targetFps: 30,
        zoom: 1,
        torch: CameraTorchMode.off,
        stabilization: CameraStabilizationMode.off,
        active: true,
        enableHdr: true,
        enableMultiCam: false,
        photoQualityPrioritization: CameraPhotoQualityPrioritization.quality,
        maxPhotoDimensions: CameraDimensions(width: 2000, height: 1200),
        barcodeScan: BarcodeScanConfig(enabled: true, formats: <BarcodeFormat>[BarcodeFormat.qr], throttleMs: 250),
      ),
    );
    expect(adapter.session(sid)!.formatId, 2);
    expect(adapter.session(sid)!.barcodeScan.enabled, isTrue);
    expect(adapter.session(sid)!.barcodeScan.throttleMs, 250);
    adapter.emitBarcodeDetected(
      BarcodeDetected(
        sessionId: sid,
        format: BarcodeFormat.qr,
        value: 'https://nativeview.org/docs/modules/camera',
        x: 0.25,
        y: 0.25,
        width: 0.5,
        height: 0.5,
      ),
    );
    expect(adapter.session(sid)!.width, 3840);
    expect(adapter.session(sid)!.height, 2160);
    expect(adapter.session(sid)!.photoWidth, 1920);
    expect(adapter.session(sid)!.photoHeight, 1080);

    await expectLater(
      host.openSession(surf, _defaultConfig(maxPhotoDimensions: const CameraDimensions(width: 0, height: 1080))),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    await expectLater(
      host.takePhoto(
        surf,
        sid,
        const PhotoCaptureOptions(
          flash: CameraFlashMode.off,
          quality: 101,
          enableHdr: false,
          enableShutterSound: false,
          outputPath: null,
          format: PhotoCaptureFormat.jpeg,
          preserveExif: true,
        ),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    final fmt0 = host.listFormats(surf, 'mem-back-wide').first;
    final closest = CameraPolicyHelpers.resolveMaxPhotoDimensions(
      fmt0,
      null,
      const <CameraConstraint>[
        CameraConstraint(
          kind: CameraConstraintKind.photoResolution,
          targetWidth: 2800,
          targetHeight: 2100,
          targetFps: 0,
          targetBool: false,
          stabilization: CameraStabilizationMode.off,
        ),
      ],
    );
    expect((closest.width, closest.height), (3024, 2268));
  });

  test('CameraHostRegistration direct FFI vtable dispatches POD L4 controls cleanly', () async {
    final adapter = InMemoryCameraAdapter();
    final host = DartCameraHost(adapter: adapter);
    final reg = CameraHostRegistration(host);
    try {
      final ops = reg.opsPointer.ref;
      expect(ops.header.interfaceId, CameraHostRegistration.serviceId);
      expect(ops.header.reserved & nvDirectOpsFlagSurfaceScoped, nvDirectOpsFlagSurfaceScoped);

      final surf = nvSurfaceToken(surfaceId: 7, reloadGen: 1);
      final sid = await host.openSession(surf, _defaultConfig());

      final capsPtr = NativeHeap.zeroed<NvHybridCameraCapabilities>(ffi.sizeOf<NvHybridCameraCapabilities>());
      try {
        final capsFn = ops.capabilities.asFunction<_CapsDart>();
        expect(capsFn(ops.hostCtx, surf, capsPtr), ModStatus.ok.code);
        expect(capsPtr.ref.hasCamera, isTrue);
        expect(capsPtr.ref.supportsRaw, isTrue);
      } finally {
        NativeHeap.free(capsPtr);
      }

      expect(ops.setZoom.asFunction<_SetZoomDart>()(ops.hostCtx, surf, sid, 2.5), ModStatus.ok.code);
      expect(adapter.session(sid)!.zoom, closeTo(2.5, 1e-5));
      expect(ops.rampZoom.asFunction<_RampZoomDart>()(ops.hostCtx, surf, sid, 4.0, 2.0), ModStatus.ok.code);
      expect(ops.cancelZoomRamp.asFunction<_CancelZoomRampDart>()(ops.hostCtx, surf, sid), ModStatus.ok.code);
      expect(
        ops.setManualExposure.asFunction<_SetManualExpDart>()(ops.hostCtx, surf, sid, 400.0, 10000000),
        ModStatus.ok.code,
      );
      expect(
        ops.setWhiteBalance.asFunction<_SetWbDart>()(
          ops.hostCtx,
          surf,
          sid,
          CameraWhiteBalanceMode.manual.rawValue,
          5600.0,
          12.0,
        ),
        ModStatus.ok.code,
      );
      expect(ops.set3aLock.asFunction<_Set3aLockDart>()(ops.hostCtx, surf, sid, 1, 1, 1), ModStatus.ok.code);
      expect(adapter.session(sid)!.lockAf, isTrue);
    } finally {
      reg.close();
    }
  });

  test('CameraPreviewNode metadata constants match generated CameraPreviewTable', () {
    expect(CameraPreviewTable.key, Key64.of('nv.camera.preview'));
    expect(CameraPreviewTable.words, 3);
    expect(CameraPreviewTable.eventsWord, 0);
    for (final f in nvCameraTables.single.fields) {
      expect(f.fits(CameraPreviewTable.words), isTrue);
    }

    // Verify TableReader defaults and packed bitfield round-trip (word 2: fit, mirror, orientationLock).
    final camRows = ByteData(CameraPreviewTable.words * 4);
    for (var i = 0; i < CameraPreviewTable.words; i++) {
      camRows.setUint32(i * 4, CameraPreviewTable.defaults[i], Endian.little);
    }
    camRows.setUint32(CameraPreviewTable.sessionId.word * 4, 42, Endian.little);
    final camReader = TableReader(
      key: CameraPreviewTable.key,
      slot: 0,
      words: CameraPreviewTable.words,
      rowCount: 1,
      rows: camRows,
    );
    expect(camReader.u32(0, CameraPreviewTable.sessionId), 42);
    expect(camReader.u32(0, CameraPreviewTable.fit), NvCameraResizeMode.cover);
    expect(camReader.u32(0, CameraPreviewTable.mirror), NvCameraMirrorMode.auto);
    expect(camReader.u32(0, CameraPreviewTable.orientationLock), NvCameraOrientationLock.auto);

    final packed = (NvCameraResizeMode.contain << CameraPreviewTable.fit.shift) |
        (NvCameraMirrorMode.always << CameraPreviewTable.mirror.shift) |
        (NvCameraOrientationLock.landscapeRight << CameraPreviewTable.orientationLock.shift);
    camRows.setUint32(CameraPreviewTable.fit.word * 4, packed, Endian.little);
    expect(camReader.u32(0, CameraPreviewTable.fit), NvCameraResizeMode.contain);
    expect(camReader.u32(0, CameraPreviewTable.mirror), NvCameraMirrorMode.always);
    expect(camReader.u32(0, CameraPreviewTable.orientationLock), NvCameraOrientationLock.landscapeRight);

    const node = CameraPreviewNode(
      nodeIndex: 5,
      sessionId: 42,
      fit: NvCameraResizeMode.contain,
      mirror: NvCameraMirrorMode.always,
      orientationLock: NvCameraOrientationLock.landscapeLeft,
    );
    expect(node.isBound, isTrue);
    expect(node.sessionId, 42);
    expect(node.fit, NvCameraResizeMode.contain);
  });
}
