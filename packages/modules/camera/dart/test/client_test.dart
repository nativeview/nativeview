import 'dart:async';
import 'dart:typed_data';

import 'package:nativeview_camera_dart/nativeview_camera_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

final class _StubCameraTransport implements NvServiceTransport {
  final List<int> closedSessions = <int>[];
  final StreamController<NvRawHostEvent> _events = StreamController<NvRawHostEvent>.broadcast();

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != CameraDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    switch (methodId) {
      case CameraDirectConstants.method_capabilities:
        final w = WireWriter();
        const CameraCapabilities(
          hasCamera: true,
          supportsPhoto: true,
          supportsVideoRecording: true,
          supportsTorch: true,
          supportsMultiCam: false,
          supportsHdr: true,
          supportsRaw: false,
          maxConcurrentSessions: 1,
        ).encodeWire(w);
        return w.toBytes();
      case CameraDirectConstants.method_listDevices:
        final w = WireWriter()..putU32(1);
        const CameraDeviceInfo(
          id: 'dart-back',
          name: 'Dart Stub Wide',
          position: CameraPosition.back,
          lensKind: CameraLensKind.wide,
          hasFlash: true,
          hasTorch: true,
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
      case CameraDirectConstants.method_closeSession:
        final r = WireReader(request);
        final sid = r.readU32();
        r.requireEnd();
        closedSessions.add(sid);
        return Uint8List(0);
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    if (methodId == CameraDirectConstants.method_openSession) {
      final r = WireReader(request);
      final cfg = CameraSessionConfig.decodeWire(r);
      r.requireEnd();
      if (cfg.deviceId == 'missing') {
        throw DirectException(ModStatus.notFound.code, 'missing device');
      }
      final ew = WireWriter()
        ..putU32(5)
        ..putU8(CameraSessionState.active.rawValue);
      _events.add(NvRawHostEvent(
        serviceId: serviceId,
        eventId: CameraDirectConstants.event_sessionStateChanged,
        flags: 0,
        payload: ew.toBytes(),
      ));
      return (WireWriter()..putU32(5)).toBytes();
    }
    if (methodId == CameraDirectConstants.method_takePhoto) {
      final r = WireReader(request);
      final sid = r.readU32();
      PhotoCaptureOptions.decodeWire(r);
      r.requireEnd();
      if (sid != 5) throw DirectException(ModStatus.notFound.code, 'bad session');
      final w = WireWriter();
      const CapturedPhoto(
        filePath: '/tmp/dart_cam.jpg',
        width: 1920,
        height: 1080,
        orientationDeg: 0,
        isMirrored: false,
        timestampNs: 99,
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
  Stream<NvRawHostEvent> events(int serviceId) => _events.stream.where((e) => e.serviceId == serviceId);

  void dispose() => unawaited(_events.close());
}

void main() {
  test('CameraClient.transport round-trips capabilities, session, photo, events, and errors', () async {
    final tx = _StubCameraTransport();
    final client = CameraClient.transport(tx);
    try {
      final caps = client.capabilities();
      expect(caps.hasCamera, isTrue);
      expect(caps.supportsPhoto, isTrue);

      final devices = client.listDevices();
      expect(devices.length, 1);
      expect(devices.first.id, 'dart-back');

      final stateFuture = client.sessionStateChanged.first;
      final sid = await client.openSession(const CameraSessionConfig(
        deviceId: 'dart-back',
        position: CameraPosition.back,
        lensKind: CameraLensKind.wide,
        formatId: null,
        constraints: <CameraConstraint>[],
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
        barcodeScan: BarcodeScanConfig(enabled: false, formats: <BarcodeFormat>[], throttleMs: 0),
      ));
      expect(sid, 5);
      expect((await stateFuture).state, CameraSessionState.active);

      final photo = await client.takePhoto(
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
      expect(photo.width, 1920);
      expect(photo.height, 1080);
      expect(photo.filePath, '/tmp/dart_cam.jpg');

      await expectLater(
        client.openSession(const CameraSessionConfig(
          deviceId: 'missing',
          position: CameraPosition.back,
          lensKind: CameraLensKind.wide,
          formatId: null,
          constraints: <CameraConstraint>[],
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
          barcodeScan: BarcodeScanConfig(enabled: false, formats: <BarcodeFormat>[], throttleMs: 0),
        )),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.notFound.code)),
      );

      client.closeSession(sid);
      expect(tx.closedSessions, <int>[5]);
    } finally {
      tx.dispose();
    }
  });
}
