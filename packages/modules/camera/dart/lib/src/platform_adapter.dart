/// Platform camera backend interface and honest unsupported default (`dart:ffi` `NvSurfaceToken`).
library;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'camera_hybrid_types.generated.dart';

/// Callbacks invoked by a [CameraPlatformAdapter] to emit push events back to `libnv_runtime`.
abstract interface class CameraEventCallbacks {
  void emitDeviceListChanged();
  void emitSessionStateChanged(NvSurfaceToken target, int sessionId, CameraSessionState state);
  void emitInterrupted(NvSurfaceToken target, int sessionId, CameraInterruptionReason reason);
  void emitThermalStateChanged(CameraThermalState state);
  void emitRecordingProgress(NvSurfaceToken target, int sessionId, int durationMs, int bytesWritten);
  void emitError(NvSurfaceToken target, int sessionId, int code, String message);
  void emitBarcodeDetected(NvSurfaceToken target, BarcodeDetected barcode);
}

/// Common surface-ownership metadata for sessions tracked by Dart/Flutter camera adapters.
abstract interface class SurfaceOwnedSession {
  int get ownerSurfaceId;
  int get ownerReloadGen;
}

/// Looks up [sessionId] in [sessions] and enforces exact `surface_scoped` ownership, throwing
/// `DirectException(ModStatus.notFound)` for missing or foreign-surface sessions.
T requireSurfaceOwnedSession<T extends SurfaceOwnedSession>(
  Map<int, T> sessions,
  NvSurfaceToken surface,
  int sessionId,
) {
  final s = sessions[sessionId];
  if (s == null || s.ownerSurfaceId != surface.surfaceId || s.ownerReloadGen != surface.reloadGen) {
    throw DirectException(ModStatus.notFound.code, 'session $sessionId not found');
  }
  return s;
}

/// Platform camera capture backend bound by [DartCameraHost].
abstract interface class CameraPlatformAdapter {
  void attachEventCallbacks(CameraEventCallbacks? callbacks);

  CameraCapabilities capabilities(NvSurfaceToken surface);
  CameraPermissionState checkPermission(NvSurfaceToken surface, bool includeAudio);
  Future<CameraPermissionState> requestPermission(NvSurfaceToken surface, bool includeAudio, {int requestId = 0});
  List<CameraDeviceInfo> listDevices(NvSurfaceToken surface);
  List<CameraFormatInfo> listFormats(NvSurfaceToken surface, String deviceId);
  Future<int> openSession(NvSurfaceToken surface, CameraSessionConfig config, {int requestId = 0});
  Future<void> configureSession(NvSurfaceToken surface, int sessionId, CameraSessionConfig config, {int requestId = 0});
  void setActive(NvSurfaceToken surface, int sessionId, bool active);
  void closeSession(NvSurfaceToken surface, int sessionId);
  void setZoom(NvSurfaceToken surface, int sessionId, double zoom);
  void setTorch(NvSurfaceToken surface, int sessionId, CameraTorchMode mode);
  void focusPoint(NvSurfaceToken surface, int sessionId, double x, double y);
  void setExposureBias(NvSurfaceToken surface, int sessionId, double ev);
  void rampZoom(NvSurfaceToken surface, int sessionId, double zoom, double rate);
  void cancelZoomRamp(NvSurfaceToken surface, int sessionId);
  void setManualExposure(NvSurfaceToken surface, int sessionId, double iso, int durationNs);
  void setWhiteBalance(
    NvSurfaceToken surface,
    int sessionId,
    CameraWhiteBalanceMode mode,
    double temperatureK,
    double tint,
  );
  void set3aLock(NvSurfaceToken surface, int sessionId, bool lockAf, bool lockAe, bool lockAwb);
  Future<CapturedPhoto> takePhoto(NvSurfaceToken surface, int sessionId, PhotoCaptureOptions opts, {int requestId = 0});
  Future<CapturedPhoto> takeSnapshot(NvSurfaceToken surface, int sessionId, SnapshotOptions opts, {int requestId = 0});
  Future<void> startRecording(NvSurfaceToken surface, int sessionId, RecordingOptions opts, {int requestId = 0});
  void pauseRecording(NvSurfaceToken surface, int sessionId);
  void resumeRecording(NvSurfaceToken surface, int sessionId);
  Future<RecordedVideo> stopRecording(NvSurfaceToken surface, int sessionId, {int requestId = 0});
  void onSurfaceTeardown(NvSurfaceToken surface);
  void cancel(int requestId);
}

/// Honest default adapter when no OS camera backend is bound.
final class UnsupportedCameraAdapter implements CameraPlatformAdapter {
  const UnsupportedCameraAdapter();

  static Never _unsupported(String op) => throw DirectException(
        ModStatus.unsupported.code,
        'no OS camera adapter bound ($op)',
      );

  @override
  void attachEventCallbacks(CameraEventCallbacks? callbacks) {}

  @override
  CameraCapabilities capabilities(NvSurfaceToken surface) => const CameraCapabilities(
        hasCamera: false,
        supportsPhoto: false,
        supportsVideoRecording: false,
        supportsTorch: false,
        supportsMultiCam: false,
        supportsHdr: false,
        supportsRaw: false,
        maxConcurrentSessions: 0,
      );

  @override
  CameraPermissionState checkPermission(NvSurfaceToken surface, bool includeAudio) =>
      CameraPermissionState.restricted;

  @override
  Future<CameraPermissionState> requestPermission(NvSurfaceToken surface, bool includeAudio, {int requestId = 0}) =>
      Future<CameraPermissionState>.value(CameraPermissionState.restricted);

  @override
  List<CameraDeviceInfo> listDevices(NvSurfaceToken surface) => const <CameraDeviceInfo>[];

  @override
  List<CameraFormatInfo> listFormats(NvSurfaceToken surface, String deviceId) =>
      throw DirectException(ModStatus.notFound.code, 'camera device $deviceId not found');

  @override
  Future<int> openSession(NvSurfaceToken surface, CameraSessionConfig config, {int requestId = 0}) =>
      Future<int>.error(DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (openSession)'));

  @override
  Future<void> configureSession(
    NvSurfaceToken surface,
    int sessionId,
    CameraSessionConfig config, {
    int requestId = 0,
  }) =>
      Future<void>.error(DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (configureSession)'));

  @override
  void setActive(NvSurfaceToken surface, int sessionId, bool active) => _unsupported('setActive');

  @override
  void closeSession(NvSurfaceToken surface, int sessionId) => _unsupported('closeSession');

  @override
  void setZoom(NvSurfaceToken surface, int sessionId, double zoom) => _unsupported('setZoom');

  @override
  void setTorch(NvSurfaceToken surface, int sessionId, CameraTorchMode mode) => _unsupported('setTorch');

  @override
  void focusPoint(NvSurfaceToken surface, int sessionId, double x, double y) => _unsupported('focusPoint');

  @override
  void setExposureBias(NvSurfaceToken surface, int sessionId, double ev) => _unsupported('setExposureBias');

  @override
  void rampZoom(NvSurfaceToken surface, int sessionId, double zoom, double rate) => _unsupported('rampZoom');

  @override
  void cancelZoomRamp(NvSurfaceToken surface, int sessionId) => _unsupported('cancelZoomRamp');

  @override
  void setManualExposure(NvSurfaceToken surface, int sessionId, double iso, int durationNs) =>
      _unsupported('setManualExposure');

  @override
  void setWhiteBalance(
    NvSurfaceToken surface,
    int sessionId,
    CameraWhiteBalanceMode mode,
    double temperatureK,
    double tint,
  ) =>
      _unsupported('setWhiteBalance');

  @override
  void set3aLock(NvSurfaceToken surface, int sessionId, bool lockAf, bool lockAe, bool lockAwb) =>
      _unsupported('set3aLock');

  @override
  Future<CapturedPhoto> takePhoto(
    NvSurfaceToken surface,
    int sessionId,
    PhotoCaptureOptions opts, {
    int requestId = 0,
  }) =>
      Future<CapturedPhoto>.error(DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (takePhoto)'));

  @override
  Future<CapturedPhoto> takeSnapshot(
    NvSurfaceToken surface,
    int sessionId,
    SnapshotOptions opts, {
    int requestId = 0,
  }) =>
      Future<CapturedPhoto>.error(DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (takeSnapshot)'));

  @override
  Future<void> startRecording(
    NvSurfaceToken surface,
    int sessionId,
    RecordingOptions opts, {
    int requestId = 0,
  }) =>
      Future<void>.error(
        DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (startRecording)'),
      );

  @override
  void pauseRecording(NvSurfaceToken surface, int sessionId) => _unsupported('pauseRecording');

  @override
  void resumeRecording(NvSurfaceToken surface, int sessionId) => _unsupported('resumeRecording');

  @override
  Future<RecordedVideo> stopRecording(NvSurfaceToken surface, int sessionId, {int requestId = 0}) =>
      Future<RecordedVideo>.error(
        DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (stopRecording)'),
      );

  @override
  void onSurfaceTeardown(NvSurfaceToken surface) {}

  @override
  void cancel(int requestId) {}
}
