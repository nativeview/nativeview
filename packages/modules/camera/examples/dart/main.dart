import 'dart:typed_data';

import 'package:nativeview_camera_dart/nativeview_camera_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

final class _DemoCameraTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    switch (methodId) {
      case CameraDirectConstants.methodCapabilities:
        final w = WireWriter();
        const CameraCapabilities(
          hasCamera: true,
          supportsPhoto: true,
          supportsVideoRecording: true,
          supportsTorch: false,
          supportsMultiCam: false,
          supportsHdr: false,
          supportsRaw: false,
          maxConcurrentSessions: 1,
        ).encodeWire(w);
        return w.toBytes();
      case CameraDirectConstants.methodListDevices:
        final w = WireWriter()..putU32(1);
        const CameraDeviceInfo(
          id: 'back-wide',
          name: 'Back Wide',
          position: CameraPosition.back,
          lensKind: CameraLensKind.wide,
          hasFlash: true,
          hasTorch: false,
          isMultiCam: false,
          minZoom: 1.0,
          maxZoom: 8.0,
          neutralZoom: 1.0,
          minExposureBias: -2.0,
          maxExposureBias: 2.0,
          sensorOrientationDeg: 0,
          minIso: 50.0,
          maxIso: 3200.0,
          minExposureDurationNs: 1000000,
          maxExposureDurationNs: 100000000,
          supportsManual3a: false,
          supportsWbGains: false,
          supportsRaw: false,
          virtualSwitchOverZoomFactors: <double>[],
        ).encodeWire(w);
        return w.toBytes();
      case CameraDirectConstants.methodCloseSession:
        return Uint8List(0);
      default:
        throw DirectException(ModStatus.unsupported.code, 'unsupported');
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    if (methodId == CameraDirectConstants.methodOpenSession) {
      return (WireWriter()..putU32(1)).toBytes();
    }
    if (methodId == CameraDirectConstants.methodTakePhoto) {
      final w = WireWriter();
      const CapturedPhoto(
        filePath: '/tmp/demo.jpg',
        width: 1920,
        height: 1080,
        orientationDeg: 0,
        isMirrored: false,
        timestampNs: 1,
        rawFilePath: null,
        iso: 100.0,
        exposureDurationNs: 10000000,
        apertureFNumber: 1.8,
        focalLengthMm: 26.0,
      ).encodeWire(w);
      return w.toBytes();
    }
    return invokeSync(serviceId, methodId, request);
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

Future<void> main() async {
  NvServiceRegistry.setDefaultTransport(_DemoCameraTransport());
  // #region quickstart
  final camera = CameraClient();
  final caps = camera.capabilities();
  final devices = camera.listDevices();

  final sid = await camera.openSession(CameraSessionConfig(
    deviceId: devices.first.id,
    position: CameraPosition.back,
    lensKind: CameraLensKind.wide,
    formatId: null,
    constraints: const <CameraConstraint>[],
    enablePhoto: true,
    enableVideo: false,
    enableAudio: false,
    enableFrameProcessor: false,
    targetFps: 30.0,
    zoom: 1.0,
    torch: CameraTorchMode.off,
    stabilization: CameraStabilizationMode.off,
    active: true,
    enableHdr: false,
    enableMultiCam: false,
    photoQualityPrioritization: CameraPhotoQualityPrioritization.balanced,
    maxPhotoDimensions: null,
    barcodeScan: const BarcodeScanConfig(enabled: false, formats: <BarcodeFormat>[], throttleMs: 0),
  ));
  final photo = await camera.takePhoto(
    sid,
    const PhotoCaptureOptions(
      flash: CameraFlashMode.off,
      quality: 90,
      enableHdr: false,
      enableShutterSound: false,
      outputPath: null,
      format: PhotoCaptureFormat.jpeg,
      preserveExif: true,
    ),
  );
  camera.closeSession(sid);
  // #endregion quickstart

  assert(caps.hasCamera && devices.isNotEmpty);
  assert(photo.width == 1920 && photo.height == 1080);
  print('Dart CameraClient example passed: ${devices.first.name} ${photo.width}x${photo.height}');
}
