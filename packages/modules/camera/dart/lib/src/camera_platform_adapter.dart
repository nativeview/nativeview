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
  Future<CapturedPhoto> takeSnapshot(NveSurfaceToken surface, int sessionId, SnapshotOptions opts, {int requestId = 0});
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
  Future<CapturedPhoto> takeSnapshot(
    NveSurfaceToken surface,
    int sessionId,
    SnapshotOptions opts, {
    int requestId = 0,
  }) =>
      Future<CapturedPhoto>.error(DirectException(ModStatus.unsupported.code, 'no OS camera adapter bound (takeSnapshot)'));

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
  static const int defaultSnapshotQuality = NveCameraPolicy.cameraDefaultSnapshotQuality;

  static int normalizeSnapshotQuality(int quality) =>
      quality <= 0 ? defaultSnapshotQuality : (quality > 100 ? 100 : quality);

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

  static void validateSessionConfig(CameraSessionConfig config) {
    final dims = config.maxPhotoDimensions;
    if (dims != null && (dims.width <= 0 || dims.height <= 0)) {
      throw DirectException(ModStatus.invalidArg.code, 'maxPhotoDimensions width and height must be > 0');
    }
  }

  static CameraDimensions resolveMaxPhotoDimensions(
    CameraFormatInfo fmt,
    CameraDimensions? requested,
    List<CameraConstraint> constraints,
  ) {
    final supported = fmt.supportedPhotoDimensions;
    final fallback = CameraDimensions(
      width: fmt.photoWidth > 0 ? fmt.photoWidth : fmt.videoWidth,
      height: fmt.photoHeight > 0 ? fmt.photoHeight : fmt.videoHeight,
    );
    if (supported.isEmpty) return fallback;
    if (requested != null) {
      CameraDimensions? bestFit;
      for (final d in supported) {
        if (d.width <= requested.width && d.height <= requested.height) {
          if (bestFit == null || d.width * d.height > bestFit.width * bestFit.height) bestFit = d;
        }
      }
      if (bestFit != null) return bestFit;
      var minD = supported.first;
      for (final d in supported.skip(1)) {
        if (d.width * d.height < minD.width * minD.height) minD = d;
      }
      return minD;
    }
    for (final c in constraints) {
      if (c.kind == CameraConstraintKind.photoResolution && c.targetWidth > 0 && c.targetHeight > 0) {
        var best = supported.first;
        for (final d in supported.skip(1)) {
          if (_cmpRes(d.width, d.height, best.width, best.height, c.targetWidth, c.targetHeight) > 0) {
            best = d;
          }
        }
        return best;
      }
    }
    var maxD = supported.first;
    for (final d in supported.skip(1)) {
      if (d.width * d.height > maxD.width * maxD.height) maxD = d;
    }
    return maxD;
  }

  static CameraFormatInfo selectBestFormat(List<CameraFormatInfo> fmts, CameraSessionConfig cfg) {
    if (cfg.formatId case final fid?) {
      for (final f in fmts) {
        if (f.formatId == fid) return f;
      }
      throw DirectException(ModStatus.notFound.code, 'format $fid not found');
    }
    var best = fmts.first;
    for (var i = 1; i < fmts.length; i++) {
      if (_compareFormats(fmts[i], best, cfg.constraints) > 0) best = fmts[i];
    }
    return best;
  }

  static int _compareFormats(CameraFormatInfo a, CameraFormatInfo b, List<CameraConstraint> constraints) {
    for (final c in constraints) {
      final cmp = switch (c.kind) {
        CameraConstraintKind.photoResolution => _cmpPhotoRes(a, b, c.targetWidth, c.targetHeight),
        CameraConstraintKind.videoResolution => _cmpRes(a.videoWidth, a.videoHeight, b.videoWidth, b.videoHeight, c.targetWidth, c.targetHeight),
        CameraConstraintKind.fps => _cmpBool(a.minFps <= c.targetFps && c.targetFps <= a.maxFps, b.minFps <= c.targetFps && c.targetFps <= b.maxFps),
        CameraConstraintKind.videoHdr => _cmpBool(a.supportsVideoHdr == c.targetBool, b.supportsVideoHdr == c.targetBool),
        CameraConstraintKind.photoHdr => _cmpBool(a.supportsPhotoHdr == c.targetBool, b.supportsPhotoHdr == c.targetBool),
        CameraConstraintKind.lowLightBoost => _cmpBool(a.supportsLowLightBoost == c.targetBool, b.supportsLowLightBoost == c.targetBool),
        CameraConstraintKind.stabilization => _cmpBool(
            c.stabilization == CameraStabilizationMode.off || c.stabilization == CameraStabilizationMode.auto || a.supportedStabilization.contains(c.stabilization),
            c.stabilization == CameraStabilizationMode.off || c.stabilization == CameraStabilizationMode.auto || b.supportedStabilization.contains(c.stabilization),
          ),
      };
      if (cmp != 0) return cmp;
    }
    final areaCmp = (a.videoWidth * a.videoHeight).compareTo(b.videoWidth * b.videoHeight);
    if (areaCmp != 0) return areaCmp;
    return a.maxFps.compareTo(b.maxFps);
  }

  static int _cmpBool(bool a, bool b) => a == b ? 0 : (a ? 1 : -1);

  static int _cmpPhotoRes(CameraFormatInfo a, CameraFormatInfo b, int tw, int th) {
    if (tw <= 0 || th <= 0) return 0;
    final ad = _bestPhotoDist(a, tw, th);
    final bd = _bestPhotoDist(b, tw, th);
    final exact = _cmpBool(ad.$1, bd.$1);
    return exact != 0 ? exact : bd.$2.compareTo(ad.$2);
  }

  static (bool, int) _bestPhotoDist(CameraFormatInfo f, int tw, int th) {
    final area = tw * th;
    var best = (f.photoWidth == tw && f.photoHeight == th, (f.photoWidth * f.photoHeight - area).abs() + (f.photoWidth - tw).abs() + (f.photoHeight - th).abs());
    for (final d in f.supportedPhotoDimensions) {
      final cand = (d.width == tw && d.height == th, (d.width * d.height - area).abs() + (d.width - tw).abs() + (d.height - th).abs());
      if ((cand.$1 && !best.$1) || (cand.$1 == best.$1 && cand.$2 < best.$2)) best = cand;
    }
    return best;
  }

  static int _cmpRes(int aw, int ah, int bw, int bh, int tw, int th) {
    if (tw <= 0 || th <= 0) return 0;
    final exact = _cmpBool(aw == tw && ah == th, bw == tw && bh == th);
    if (exact != 0) return exact;
    final area = tw * th;
    final ad = (aw * ah - area).abs() + (aw - tw).abs() + (ah - th).abs();
    final bd = (bw * bh - area).abs() + (bw - tw).abs() + (bh - th).abs();
    return bd.compareTo(ad);
  }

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
