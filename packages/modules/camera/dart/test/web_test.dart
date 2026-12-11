/// Web-safe test suite verifying `package:nativeview_camera_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'package:nativeview_camera_dart/web.dart';
import 'package:test/test.dart';

const CameraDeviceInfo _backDevice = CameraDeviceInfo(
  id: 'web-back-wide',
  name: 'Web Back Wide',
  position: CameraPosition.back,
  lensKind: CameraLensKind.wide,
  hasFlash: true,
  hasTorch: true,
  isMultiCam: false,
  minZoom: 0.5,
  maxZoom: 8.0,
  neutralZoom: 1.0,
  minExposureBias: -3.0,
  maxExposureBias: 3.0,
  sensorOrientationDeg: 90,
  minIso: 50.0,
  maxIso: 3200.0,
  minExposureDurationNs: 100000,
  maxExposureDurationNs: 500000000,
  supportsManual3a: true,
  supportsWbGains: true,
  supportsRaw: true,
  virtualSwitchOverZoomFactors: <double>[2.0],
);

const List<CameraFormatInfo> _formats = <CameraFormatInfo>[
  CameraFormatInfo(
    formatId: 1,
    photoWidth: 4032,
    photoHeight: 3024,
    supportedPhotoDimensions: <CameraDimensions>[
      CameraDimensions(width: 1920, height: 1080),
      CameraDimensions(width: 4032, height: 3024),
    ],
    videoWidth: 1920,
    videoHeight: 1080,
    minFps: 15.0,
    maxFps: 60.0,
    supportsVideoHdr: true,
    supportsPhotoHdr: true,
    supportsLowLightBoost: true,
    pixelFormat: CameraPixelFormatKind.nv12,
    supportedStabilization: <CameraStabilizationMode>[
      CameraStabilizationMode.off,
      CameraStabilizationMode.cinematic,
    ],
  ),
  CameraFormatInfo(
    formatId: 2,
    photoWidth: 4032,
    photoHeight: 3024,
    supportedPhotoDimensions: <CameraDimensions>[
      CameraDimensions(width: 1920, height: 1080),
      CameraDimensions(width: 3840, height: 2160),
    ],
    videoWidth: 3840,
    videoHeight: 2160,
    minFps: 24.0,
    maxFps: 30.0,
    supportsVideoHdr: false,
    supportsPhotoHdr: true,
    supportsLowLightBoost: false,
    pixelFormat: CameraPixelFormatKind.p010,
    supportedStabilization: <CameraStabilizationMode>[CameraStabilizationMode.off],
  ),
];

void main() {
  test('CameraPolicyHelpers clamps zoom, exposure, manual 3A, white balance, and disk thresholds', () {
    expect(CameraPolicyHelpers.clampZoom(99.0, _backDevice), 8.0);
    expect(CameraPolicyHelpers.clampZoom(double.nan, _backDevice), 1.0);
    expect(CameraPolicyHelpers.clampExposureBias(-9.0, _backDevice), -3.0);
    expect(CameraPolicyHelpers.clampExposureBias(double.infinity, _backDevice), 0.0);

    final ramp = CameraPolicyHelpers.validateAndClampZoomRamp(12.0, 500.0, _backDevice);
    expect(ramp.zoom, 8.0);
    expect(ramp.rate, CameraPolicyHelpers.maxZoomRampRate);
    expect(
      () => CameraPolicyHelpers.validateAndClampZoomRamp(0.0, 1.0, _backDevice),
      throwsA(isA<Exception>()),
    );

    final exp = CameraPolicyHelpers.validateAndClampManualExposure(6400.0, 10, _backDevice);
    expect(exp.iso, 3200.0);
    expect(exp.durationNs, 100000);

    final wb = CameraPolicyHelpers.validateAndClampWhiteBalance(
      CameraWhiteBalanceMode.manual,
      15000.0,
      -500.0,
      _backDevice,
    );
    expect(wb.temperatureK, CameraPolicyHelpers.maxWbTemperatureK);
    expect(wb.tint, -CameraPolicyHelpers.maxWbTintAbs);

    expect(CameraPolicyHelpers.hasDiskSpaceToStart(NvCameraPolicy.cameraMinStartDiskBytes), isTrue);
    expect(CameraPolicyHelpers.hasDiskSpaceToStart(NvCameraPolicy.cameraMinStartDiskBytes - 1), isFalse);
    expect(CameraPolicyHelpers.shouldStopForLowDisk(NvCameraPolicy.cameraMinStopDiskBytes - 1), isTrue);
    expect(CameraPolicyHelpers.normalizeSnapshotQuality(0), NvCameraPolicy.cameraDefaultSnapshotQuality);
    expect(CameraPolicyHelpers.normalizeSnapshotQuality(120), 100);
  });

  test('CameraPolicyHelpers negotiates formats, photo dimensions, and RAW+JPEG paths', () {
    const cfg = CameraSessionConfig(
      deviceId: '',
      position: CameraPosition.back,
      lensKind: CameraLensKind.wide,
      formatId: null,
      constraints: <CameraConstraint>[
        CameraConstraint(
          kind: CameraConstraintKind.fps,
          targetWidth: 0,
          targetHeight: 0,
          targetFps: 60.0,
          targetBool: false,
          stabilization: CameraStabilizationMode.off,
        ),
      ],
      enablePhoto: true,
      enableVideo: true,
      enableAudio: false,
      enableFrameProcessor: false,
      targetFps: 60.0,
      enableHdr: true,
      enableMultiCam: false,
      active: true,
      torch: CameraTorchMode.off,
      stabilization: CameraStabilizationMode.off,
      zoom: 1.0,
      photoQualityPrioritization: CameraPhotoQualityPrioritization.balanced,
      maxPhotoDimensions: CameraDimensions(width: 2000, height: 2000),
      barcodeScan: BarcodeScanConfig(enabled: true, formats: <BarcodeFormat>[BarcodeFormat.qr], throttleMs: 250),
    );
    CameraPolicyHelpers.validateSessionConfig(cfg);
    final chosen = CameraPolicyHelpers.selectBestFormat(_formats, cfg);
    expect(chosen.formatId, 1);

    final dims = CameraPolicyHelpers.resolveMaxPhotoDimensions(chosen, cfg.maxPhotoDimensions, cfg.constraints);
    expect(dims.width, 1920);
    expect(dims.height, 1080);

    final rawPair = CameraPolicyHelpers.resolvePhotoPaths(PhotoCaptureFormat.rawPlusJpeg, '/shots/pic.dng', 1);
    expect(rawPair.primaryPath, '/shots/pic.jpg');
    expect(rawPair.rawPath, '/shots/pic.dng');
  });

  test('CameraPreviewNode, CameraPreviewTable metadata, and generated enums are web-safe', () {
    expect(NvCameraTables.all, isNotEmpty);
    expect(CameraPreviewTable.words, 3);
    const node = CameraPreviewNode(
      nodeIndex: 4,
      sessionId: 7,
      fit: 0,
      mirror: 1,
      orientationLock: 0,
    );
    expect(node.isBound, isTrue);
    expect(CameraPermissionState.fromRaw(CameraPermissionState.granted.rawValue), CameraPermissionState.granted);
    expect(CameraPosition.fromRaw(CameraPosition.front.rawValue), CameraPosition.front);
  });
}
