/// Web-safe (zero `dart:ffi`) single-source camera validation, clamping, format negotiation, and
/// photo-path helpers consuming [NvCameraPolicy] (`nv_camera_policy.generated.dart`).
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'camera_hybrid_types.generated.dart';
import 'nv_camera_barcode_policy.generated.dart';
import 'nv_camera_policy.generated.dart';

/// Shared pure-Dart validation, clamping, and negotiation helpers consuming single-source
/// [NvCameraPolicy] constants.
abstract final class CameraPolicyHelpers {
  static const int minStartDiskBytes = NvCameraPolicy.cameraMinStartDiskBytes;
  static const int minStopDiskBytes = NvCameraPolicy.cameraMinStopDiskBytes;
  static const double minZoomRampRate = NvCameraPolicy.cameraMinZoomRampRateTenths / 10.0;
  static const double maxZoomRampRate = NvCameraPolicy.cameraMaxZoomRampRateTenths / 10.0;
  static const double minWbTemperatureK = NvCameraPolicy.cameraMinWbTemperatureK * 1.0;
  static const double maxWbTemperatureK = NvCameraPolicy.cameraMaxWbTemperatureK * 1.0;
  static const double maxWbTintAbs = NvCameraPolicy.cameraMaxWbTintAbs * 1.0;
  static const int defaultSnapshotQuality = NvCameraPolicy.cameraDefaultSnapshotQuality;
  static const int defaultBarcodeThrottleMs = NvCameraBarcodePolicy.cameraDefaultBarcodeThrottleMs;
  static const int maxBarcodeValueBytes = NvCameraBarcodePolicy.cameraMaxBarcodeValueBytes;

  static int normalizeBarcodeThrottleMs(int throttleMs) =>
      throttleMs <= 0 ? defaultBarcodeThrottleMs : throttleMs;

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
        : '/tmp/nv_camera_photo_$seq.$ext';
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
