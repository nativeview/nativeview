/// Platform camera backend interface, honest unsupported default, and single-source policy helpers
/// reading `NveCameraPolicy` (`nve_camera_policy.generated.dart`).
library;

import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';

import 'camera_hybrid.generated.dart';
import 'nve_camera_policy.generated.dart';

/// Callbacks invoked by a [CameraPlatformAdapter] to emit push events back to `libnve_runtime`.
abstract interface class CameraEventCallbacks {
  void emitDeviceListChanged();
  void emitSessionStateChanged(NveSurfaceToken target, int sessionId, CameraSessionState state);
  void emitInterrupted(NveSurfaceToken target, int sessionId, CameraInterruptionReason reason);
  void emitThermalStateChanged(CameraThermalState state);
  void emitRecordingProgress(NveSurfaceToken target, int sessionId, int durationMs, int bytesWritten);
  void emitError(NveSurfaceToken target, int sessionId, int code, String message);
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
  NveSurfaceToken surface,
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

  CameraCapabilities capabilities(NveSurfaceToken surface);
  CameraPermissionState checkPermission(NveSurfaceToken surface, bool includeAudio);
  Future<CameraPermissionState> requestPermission(NveSurfaceToken surface, bool includeAudio, {int requestId = 0});
  List<CameraDeviceInfo> listDevices(NveSurfaceToken surface);
  List<CameraFormatInfo> listFormats(NveSurfaceToken surface, String deviceId);
  Future<int> openSession(NveSurfaceToken surface, CameraSessionConfig config, {int requestId = 0});
  Future<void> configureSession(NveSurfaceToken surface, int sessionId, CameraSessionConfig config, {int requestId = 0});
  void setActive(NveSurfaceToken surface, int sessionId, bool active);
  void closeSession(NveSurfaceToken surface, int sessionId);
  void setZoom(NveSurfaceToken surface, int sessionId, double zoom);
  void setTorch(NveSurfaceToken surface, int sessionId, CameraTorchMode mode);
  void focusPoint(NveSurfaceToken surface, int sessionId, double x, double y);
  void setExposureBias(NveSurfaceToken surface, int sessionId, double ev);
  void rampZoom(NveSurfaceToken surface, int sessionId, double zoom, double rate);
  void cancelZoomRamp(NveSurfaceToken surface, int sessionId);
  void setManualExposure(NveSurfaceToken surface, int sessionId, double iso, int durationNs);
  void setWhiteBalance(
    NveSurfaceToken surface,
    int sessionId,
    CameraWhiteBalanceMode mode,
    double temperatureK,
    double tint,
  );
  void set3aLock(NveSurfaceToken surface, int sessionId, bool lockAf, bool lockAe, bool lockAwb);
  Future<CapturedPhoto> takePhoto(NveSurfaceToken surface, int sessionId, PhotoCaptureOptions opts, {int requestId = 0});
  Future<void> startRecording(NveSurfaceToken surface, int sessionId, RecordingOptions opts, {int requestId = 0});
  void pauseRecording(NveSurfaceToken surface, int sessionId);
  void resumeRecording(NveSurfaceToken surface, int sessionId);
  Future<RecordedVideo> stopRecording(NveSurfaceToken surface, int sessionId, {int requestId = 0});
  void onSurfaceTeardown(NveSurfaceToken surface);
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
  CameraCapabilities capabilities(NveSurfaceToken surface) => const CameraCapabilities(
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
  CameraPermissionState checkPermission(NveSurfaceToken surface, bool includeAudio) =>
      CameraPermissionState.restricted;

  @override
  Future<CameraPermissionState> requestPermission(NveSurfaceToken surface, bool includeAudio, {int requestId = 0}) =>
      Future<CameraPermissionState>.value(CameraPermissionState.restricted);

  @override
  List<CameraDeviceInfo> listDevices(NveSurfaceToken surface) => const <CameraDeviceInfo>[];

  @override
  List<CameraFormatInfo> listFormats(NveSurfaceToken surface, String deviceId) =>
      throw DirectException(ModStatus.notFound.code, 'camera device $deviceId not found');

  @override
  Future<int> openSession(NveSurfaceToken surface, CameraSessionConfig config, {int requestId = 0}) =>
      Future<int>.error(DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (openSession)'));

  @override
  Future<void> configureSession(
    NveSurfaceToken surface,
    int sessionId,
    CameraSessionConfig config, {
    int requestId = 0,
  }) =>
      Future<void>.error(DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (configureSession)'));

  @override
  void setActive(NveSurfaceToken surface, int sessionId, bool active) => _unsupported('setActive');

  @override
  void closeSession(NveSurfaceToken surface, int sessionId) => _unsupported('closeSession');

  @override
  void setZoom(NveSurfaceToken surface, int sessionId, double zoom) => _unsupported('setZoom');

  @override
  void setTorch(NveSurfaceToken surface, int sessionId, CameraTorchMode mode) => _unsupported('setTorch');

  @override
  void focusPoint(NveSurfaceToken surface, int sessionId, double x, double y) => _unsupported('focusPoint');

  @override
  void setExposureBias(NveSurfaceToken surface, int sessionId, double ev) => _unsupported('setExposureBias');

  @override
  void rampZoom(NveSurfaceToken surface, int sessionId, double zoom, double rate) => _unsupported('rampZoom');

  @override
  void cancelZoomRamp(NveSurfaceToken surface, int sessionId) => _unsupported('cancelZoomRamp');

  @override
  void setManualExposure(NveSurfaceToken surface, int sessionId, double iso, int durationNs) =>
      _unsupported('setManualExposure');

  @override
  void setWhiteBalance(
    NveSurfaceToken surface,
    int sessionId,
    CameraWhiteBalanceMode mode,
    double temperatureK,
    double tint,
  ) =>
      _unsupported('setWhiteBalance');

  @override
  void set3aLock(NveSurfaceToken surface, int sessionId, bool lockAf, bool lockAe, bool lockAwb) =>
      _unsupported('set3aLock');

  @override
  Future<CapturedPhoto> takePhoto(
    NveSurfaceToken surface,
    int sessionId,
    PhotoCaptureOptions opts, {
    int requestId = 0,
  }) =>
      Future<CapturedPhoto>.error(DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (takePhoto)'));

  @override
  Future<void> startRecording(
    NveSurfaceToken surface,
    int sessionId,
    RecordingOptions opts, {
    int requestId = 0,
  }) =>
      Future<void>.error(
        DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (startRecording)'),
      );

  @override
  void pauseRecording(NveSurfaceToken surface, int sessionId) => _unsupported('pauseRecording');

  @override
  void resumeRecording(NveSurfaceToken surface, int sessionId) => _unsupported('resumeRecording');

  @override
  Future<RecordedVideo> stopRecording(NveSurfaceToken surface, int sessionId, {int requestId = 0}) =>
      Future<RecordedVideo>.error(
        DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (stopRecording)'),
      );

  @override
  void onSurfaceTeardown(NveSurfaceToken surface) {}

  @override
  void cancel(int requestId) {}
}

/// Shared pure-Dart validation, clamping, and negotiation helpers consuming single-source
/// [NveCameraPolicy] constants.
abstract final class CameraPolicyHelpers {
  static const int minStartDiskBytes = NveCameraPolicy.cameraMinStartDiskBytes;
  static const int minStopDiskBytes = NveCameraPolicy.cameraMinStopDiskBytes;
  static const double minZoomRampRate = NveCameraPolicy.cameraMinZoomRampRateTenths / 10.0;
  static const double maxZoomRampRate = NveCameraPolicy.cameraMaxZoomRampRateTenths / 10.0;
  static const double minWbTemperatureK = NveCameraPolicy.cameraMinWbTemperatureK * 1.0;
  static const double maxWbTemperatureK = NveCameraPolicy.cameraMaxWbTemperatureK * 1.0;
  static const double maxWbTintAbs = NveCameraPolicy.cameraMaxWbTintAbs * 1.0;

  static double clampZoom(double requested, CameraDeviceInfo device) {
    final minZ = device.minZoom.isFinite && device.minZoom > 0 ? device.minZoom : 1.0;
    final maxZ = device.maxZoom.isFinite && device.maxZoom >= minZ ? device.maxZoom : minZ;
    final neutral = device.neutralZoom.isFinite && device.neutralZoom > 0
        ? device.neutralZoom.clamp(minZ, maxZ)
        : 1.0.clamp(minZ, maxZ);
    if (!requested.isFinite || requested <= 0) return neutral;
    return requested.clamp(minZ, maxZ);
  }

  static double clampExposureBias(double requested, CameraDeviceInfo device) {
    final minEv = device.minExposureBias.isFinite ? device.minExposureBias : 0.0;
    final maxEv = device.maxExposureBias.isFinite && device.maxExposureBias >= minEv ? device.maxExposureBias : minEv;
    if (!requested.isFinite) return 0.0.clamp(minEv, maxEv);
    return requested.clamp(minEv, maxEv);
  }

  static ({double zoom, double rate}) validateAndClampZoomRamp(double zoom, double rate, CameraDeviceInfo device) {
    if (!zoom.isFinite || zoom <= 0 || !rate.isFinite || rate <= 0) {
      throw DirectException(ModStatus.invalidArg.code, 'zoom ramp target and rate must be finite and > 0');
    }
    return (zoom: clampZoom(zoom, device), rate: rate.clamp(minZoomRampRate, maxZoomRampRate));
  }

  static ({double iso, int durationNs}) validateAndClampManualExposure(
    double iso,
    int durationNs,
    CameraDeviceInfo device,
  ) {
    if (!iso.isFinite || iso <= 0 || durationNs <= 0) {
      throw DirectException(ModStatus.invalidArg.code, 'manual exposure iso and durationNs must be finite and > 0');
    }
    if (!device.supportsManual3a) {
      throw DirectException(ModStatus.unsupported.code, 'device does not support manual 3A');
    }
    final minIso = device.minIso.isFinite && device.minIso > 0 ? device.minIso : 1.0;
    final maxIso = device.maxIso.isFinite && device.maxIso >= minIso ? device.maxIso : minIso;
    final minDur = device.minExposureDurationNs > 0 ? device.minExposureDurationNs : 1;
    final maxDur = device.maxExposureDurationNs >= minDur ? device.maxExposureDurationNs : minDur;
    return (iso: iso.clamp(minIso, maxIso), durationNs: durationNs.clamp(minDur, maxDur));
  }

  static ({CameraWhiteBalanceMode mode, double temperatureK, double tint}) validateAndClampWhiteBalance(
    CameraWhiteBalanceMode mode,
    double temperatureK,
    double tint,
    CameraDeviceInfo device,
  ) {
    if (!temperatureK.isFinite || !tint.isFinite) {
      throw DirectException(ModStatus.invalidArg.code, 'white balance temperatureK and tint must be finite');
    }
    if (mode == CameraWhiteBalanceMode.manual) {
      if (temperatureK <= 0) {
        throw DirectException(ModStatus.invalidArg.code, 'manual white balance temperatureK must be > 0');
      }
      if (!device.supportsWbGains) {
        throw DirectException(ModStatus.unsupported.code, 'device does not support manual white-balance gains');
      }
    }
    return (
      mode: mode,
      temperatureK: temperatureK.clamp(minWbTemperatureK, maxWbTemperatureK),
      tint: tint.clamp(-maxWbTintAbs, maxWbTintAbs),
    );
  }

  static bool hasDiskSpaceToStart(int availableBytes) => availableBytes >= minStartDiskBytes;
  static bool shouldStopForLowDisk(int availableBytes) => availableBytes < minStopDiskBytes;

  static ({String primaryPath, String? rawPath}) resolvePhotoPaths(
    PhotoCaptureFormat format,
    String? requestedPath,
    int seq,
  ) {
    final ext = switch (format) {
      PhotoCaptureFormat.heif => 'heic',
      PhotoCaptureFormat.rawDng || PhotoCaptureFormat.appleProRaw => 'dng',
      PhotoCaptureFormat.jpeg || PhotoCaptureFormat.rawPlusJpeg => 'jpg',
    };
    var primary = (requestedPath != null && requestedPath.isNotEmpty)
        ? requestedPath
        : '/tmp/nve_camera_photo_$seq.$ext';
    switch (format) {
      case PhotoCaptureFormat.jpeg:
      case PhotoCaptureFormat.heif:
        return (primaryPath: primary, rawPath: null);
      case PhotoCaptureFormat.rawDng:
      case PhotoCaptureFormat.appleProRaw:
        return (primaryPath: primary, rawPath: primary);
      case PhotoCaptureFormat.rawPlusJpeg:
        final rawPath = _replaceExtension(primary, 'dng');
        if (primary.toLowerCase().endsWith('.dng')) {
          primary = _replaceExtension(primary, 'jpg');
        }
        return (primaryPath: primary, rawPath: rawPath);
    }
  }

  static String _replaceExtension(String path, String newExt) {
    final slash = path.lastIndexOf('/');
    final dot = path.lastIndexOf('.');
    if (dot > slash) {
      return '${path.substring(0, dot)}.$newExt';
    }
    return '$path.$newExt';
  }
}
