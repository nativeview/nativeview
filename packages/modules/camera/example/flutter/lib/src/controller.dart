import 'dart:async' show unawaited;

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:nativeview_camera_flutter/web.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart' show NvImageSampling;

/// Sample device profiles used when running without an attached native Darwin/Android camera plugin.
final List<CameraDeviceInfo> kShowcaseCameraDevices = <CameraDeviceInfo>[
  const CameraDeviceInfo(
    id: 'back-wide',
    name: 'Back Wide 24mm',
    position: CameraPosition.back,
    lensKind: CameraLensKind.wide,
    hasFlash: true,
    hasTorch: true,
    isMultiCam: true,
    minZoom: 0.5,
    maxZoom: 10.0,
    neutralZoom: 1.0,
    minExposureBias: -3.0,
    maxExposureBias: 3.0,
    sensorOrientationDeg: 90,
    minIso: 32.0,
    maxIso: 3200.0,
    minExposureDurationNs: 100000,
    maxExposureDurationNs: 250000000,
    supportsManual3a: true,
    supportsWbGains: true,
    supportsRaw: true,
    virtualSwitchOverZoomFactors: <double>[1.0, 3.0],
  ),
  const CameraDeviceInfo(
    id: 'front-truedepth',
    name: 'Front TrueDepth',
    position: CameraPosition.front,
    lensKind: CameraLensKind.trueDepth,
    hasFlash: true,
    hasTorch: false,
    isMultiCam: false,
    minZoom: 1.0,
    maxZoom: 2.0,
    neutralZoom: 1.0,
    minExposureBias: -2.0,
    maxExposureBias: 2.0,
    sensorOrientationDeg: 270,
    minIso: 50.0,
    maxIso: 1600.0,
    minExposureDurationNs: 200000,
    maxExposureDurationNs: 100000000,
    supportsManual3a: false,
    supportsWbGains: false,
    supportsRaw: false,
    virtualSwitchOverZoomFactors: <double>[],
  ),
];

/// Stateful controller driving `FlutterCameraTextureRegistry`, `CameraTextureLayerPainter`
/// geometry calculations, and single-source `CameraPolicyHelpers`.
class CameraShowcaseController extends ChangeNotifier {
  CameraShowcaseController({
    MethodChannel? channel,
    List<CameraDeviceInfo>? devices,
  })  : _registry = FlutterCameraTextureRegistry(channel: channel),
        _devices = List<CameraDeviceInfo>.unmodifiable(devices ?? kShowcaseCameraDevices) {
    if (_devices.isEmpty) {
      throw ArgumentError.value(devices, 'devices', 'must contain at least one camera device');
    }
    _registry.addListener(_onRegistryChanged);
  }

  static const int maxLogEntries = 32;

  final FlutterCameraTextureRegistry _registry;
  final List<CameraDeviceInfo> _devices;

  int _deviceIndex = 0;
  int _sessionId = 0;
  int _nextSessionId = 1;
  int _sessionOpGen = 0;
  bool _disposed = false;
  bool _nativePluginAvailable = false;

  int _fitMode = NvCameraResizeMode.cover;
  int _mirrorMode = NvCameraMirrorMode.auto;
  int _orientationLock = NvCameraOrientationLock.auto;
  int _sampling = NvImageSampling.auto;

  double _zoom = 1.0;
  double _exposureEv = 0.0;
  CameraWhiteBalanceMode _wbMode = CameraWhiteBalanceMode.auto;
  double _wbTemperatureK = 5500.0;
  double _wbTint = 0.0;
  int _snapshotQuality = CameraPolicyHelpers.defaultSnapshotQuality;

  String _statusLine = 'Idle — tap Start Session to acquire a Flutter texture or inspect geometry.';
  String _lastPolicyReport = 'Policy ready (min start disk: ${CameraPolicyHelpers.minStartDiskBytes} B)';
  final List<String> _events = <String>[];

  FlutterCameraTextureRegistry get registry => _registry;
  List<CameraDeviceInfo> get devices => _devices;
  CameraDeviceInfo get activeDevice => _devices[_deviceIndex];
  int get sessionId => _sessionId;
  bool get isSessionActive => _sessionId != 0;
  bool get nativePluginAvailable => _nativePluginAvailable;

  CameraTextureEntry? get activeTexture => _sessionId == 0 ? null : _registry.entryFor(_sessionId);
  int get fitMode => _fitMode;
  int get mirrorMode => _mirrorMode;
  int get orientationLock => _orientationLock;
  int get sampling => _sampling;

  double get zoom => _zoom;
  double get exposureEv => _exposureEv;
  CameraWhiteBalanceMode get wbMode => _wbMode;
  double get wbTemperatureK => _wbTemperatureK;
  double get wbTint => _wbTint;
  int get snapshotQuality => _snapshotQuality;

  String get statusLine => _statusLine;
  String get lastPolicyReport => _lastPolicyReport;
  List<String> get events => List<String>.unmodifiable(_events);

  int get effectiveRotationDeg => CameraTextureLayerPainter.resolveRotationDeg(
        activeTexture?.orientationDeg ?? activeDevice.sensorOrientationDeg,
        _orientationLock,
      );

  bool get effectiveMirrored => CameraTextureLayerPainter.shouldMirror(
        _mirrorMode,
        activeTexture?.isMirrored ?? (activeDevice.position == CameraPosition.front),
      );

  FilterQuality get effectiveFilterQuality => CameraTextureLayerPainter.resolveFilterQuality(_sampling);

  Rect computePreviewDestRect(Rect bounds) {
    final rot = effectiveRotationDeg;
    final quarterTurn = (rot % 180) != 0;
    final rawW = activeTexture?.width ?? 1920;
    final rawH = activeTexture?.height ?? 1080;
    final effW = quarterTurn ? rawH : rawW;
    final effH = quarterTurn ? rawW : rawH;
    return CameraTextureLayerPainter.computeDestRect(bounds, effW, effH, _fitMode);
  }

  void _onRegistryChanged() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  void _log(String msg) {
    _events.insert(0, msg);
    if (_events.length > maxLogEntries) {
      _events.removeRange(maxLogEntries, _events.length);
    }
  }

  Future<void> _safeReleaseTexture(int sid) async {
    try {
      await _registry.releaseTexture(sid);
    } on PlatformException catch (e) {
      if (!_disposed) {
        _log('Plugin release error: ${e.code} (${e.message ?? ''})');
      }
    }
  }

  Future<void> startSession() async {
    if (_disposed) return;
    final gen = ++_sessionOpGen;
    if (_sessionId != 0) {
      final prevSid = _sessionId;
      _sessionId = 0;
      await _safeReleaseTexture(prevSid);
      if (_disposed || _sessionOpGen != gen) return;
    }
    final sid = _nextSessionId++;
    final initialDeviceIndex = _deviceIndex;
    final initialIsFront = activeDevice.position == CameraPosition.front;
    CameraTextureEntry? entry;
    try {
      entry = await _registry.acquireTexture(
        sid,
        width: 1280,
        height: 720,
        isMirrored: initialIsFront,
      );
      if (_disposed || _sessionOpGen != gen) {
        if (entry != null) {
          await _safeReleaseTexture(sid);
        }
        return;
      }
      _nativePluginAvailable = entry != null;
    } on MissingPluginException {
      if (_disposed || _sessionOpGen != gen) return;
      _nativePluginAvailable = false;
    } on PlatformException catch (e) {
      if (_disposed || _sessionOpGen != gen) return;
      _nativePluginAvailable = false;
      _log('Plugin channel error: ${e.code} (${e.message ?? ''})');
    }
    if (_disposed || _sessionOpGen != gen) {
      if (entry != null) {
        await _safeReleaseTexture(sid);
      }
      return;
    }
    _sessionId = sid;
    final currentDevice = activeDevice;
    final currentIsFront = currentDevice.position == CameraPosition.front;
    if (entry != null) {
      if (_deviceIndex != initialDeviceIndex) {
        _registry.updateGeometry(
          sid,
          width: entry.width,
          height: entry.height,
          orientationDeg: currentDevice.sensorOrientationDeg,
          isMirrored: currentIsFront,
        );
      }
      final synced = _registry.entryFor(sid) ?? entry;
      _statusLine = 'Live native texture #${synced.textureId} (session #$sid · ${synced.width}x${synced.height})';
      _log('Acquired native texture #${synced.textureId} for session #$sid');
    } else {
      _registry.register(CameraTextureEntry(
        sessionId: sid,
        textureId: -1,
        width: 1280,
        height: 720,
        orientationDeg: currentDevice.sensorOrientationDeg,
        isMirrored: currentIsFront,
      ));
      _statusLine = 'Session #$sid active (geometry preview; native plugin channel not attached)';
      _log('Started local geometry session #$sid on ${currentDevice.name}');
    }
    notifyListeners();
  }

  Future<void> stopSession() async {
    if (_disposed) return;
    final gen = ++_sessionOpGen;
    if (_sessionId == 0) return;
    final sid = _sessionId;
    _sessionId = 0;
    await _safeReleaseTexture(sid);
    if (_disposed || _sessionOpGen != gen) return;
    _statusLine = 'Stopped session #$sid';
    _log('Released session #$sid');
    notifyListeners();
  }

  void switchDevice() {
    if (_disposed || _devices.isEmpty) return;
    _deviceIndex = (_deviceIndex + 1) % _devices.length;
    final dev = activeDevice;
    _zoom = CameraPolicyHelpers.clampZoom(_zoom, dev);
    _exposureEv = CameraPolicyHelpers.clampExposureBias(_exposureEv, dev);
    if (_sessionId != 0) {
      _registry.updateGeometry(
        _sessionId,
        width: 1280,
        height: 720,
        orientationDeg: dev.sensorOrientationDeg,
        isMirrored: dev.position == CameraPosition.front,
      );
    }
    _statusLine = 'Selected ${dev.name}';
    _log('Switched device -> ${dev.name} (zoom ${_zoom.toStringAsFixed(1)}x)');
    notifyListeners();
  }

  void cycleFitMode() {
    if (_disposed) return;
    _fitMode = switch (_fitMode) {
      NvCameraResizeMode.cover => NvCameraResizeMode.contain,
      NvCameraResizeMode.contain => NvCameraResizeMode.fill,
      _ => NvCameraResizeMode.cover,
    };
    _log('Fit mode -> ${fitLabel(_fitMode)}');
    notifyListeners();
  }

  void cycleMirrorMode() {
    if (_disposed) return;
    _mirrorMode = switch (_mirrorMode) {
      NvCameraMirrorMode.auto => NvCameraMirrorMode.always,
      NvCameraMirrorMode.always => NvCameraMirrorMode.never,
      _ => NvCameraMirrorMode.auto,
    };
    _log('Mirror mode -> ${mirrorLabel(_mirrorMode)}');
    notifyListeners();
  }

  void cycleOrientationLock() {
    if (_disposed) return;
    _orientationLock = switch (_orientationLock) {
      NvCameraOrientationLock.auto => NvCameraOrientationLock.portrait,
      NvCameraOrientationLock.portrait => NvCameraOrientationLock.landscapeLeft,
      NvCameraOrientationLock.landscapeLeft => NvCameraOrientationLock.landscapeRight,
      NvCameraOrientationLock.landscapeRight => NvCameraOrientationLock.portraitUpsideDown,
      _ => NvCameraOrientationLock.auto,
    };
    _log('Orientation lock -> ${orientationLabel(_orientationLock)} (${effectiveRotationDeg}deg)');
    notifyListeners();
  }

  void cycleSampling() {
    if (_disposed) return;
    _sampling = switch (_sampling) {
      NvImageSampling.auto => NvImageSampling.high,
      NvImageSampling.high => NvImageSampling.linear,
      NvImageSampling.linear => NvImageSampling.nearest,
      _ => NvImageSampling.auto,
    };
    _log('Sampling -> ${samplingLabel(_sampling)} (${effectiveFilterQuality.name})');
    notifyListeners();
  }

  void applyZoom(double requested) {
    if (_disposed) return;
    final clamped = CameraPolicyHelpers.clampZoom(requested, activeDevice);
    _zoom = clamped;
    _lastPolicyReport = 'Zoom req=${requested.toStringAsFixed(1)}x -> clamped=${clamped.toStringAsFixed(2)}x';
    _log(_lastPolicyReport);
    notifyListeners();
  }

  void applyExposureBias(double requested) {
    if (_disposed) return;
    final clamped = CameraPolicyHelpers.clampExposureBias(requested, activeDevice);
    _exposureEv = clamped;
    _lastPolicyReport = 'EV req=${requested.toStringAsFixed(1)} -> clamped=${clamped.toStringAsFixed(1)}';
    _log(_lastPolicyReport);
    notifyListeners();
  }

  void applyWhiteBalance(CameraWhiteBalanceMode mode, double tempK, double tint) {
    if (_disposed) return;
    try {
      final res = CameraPolicyHelpers.validateAndClampWhiteBalance(mode, tempK, tint, activeDevice);
      _wbMode = res.mode;
      _wbTemperatureK = res.temperatureK;
      _wbTint = res.tint;
      _lastPolicyReport =
          'WB ${res.mode.name} ${res.temperatureK.toStringAsFixed(0)}K tint ${res.tint.toStringAsFixed(1)}';
    } on DirectException catch (e) {
      _lastPolicyReport = 'WB rejected (status=${e.statusCode}): ${e.message}';
    }
    _log(_lastPolicyReport);
    notifyListeners();
  }

  void runPolicyProbe() {
    if (_disposed) return;
    final ramp = CameraPolicyHelpers.validateAndClampZoomRamp(99.0, 999.0, activeDevice);
    final normQ = CameraPolicyHelpers.normalizeSnapshotQuality(0);
    _snapshotQuality = normQ;
    final canStartLow = CameraPolicyHelpers.hasDiskSpaceToStart(CameraPolicyHelpers.minStartDiskBytes - 1);
    final mustStopLow = CameraPolicyHelpers.shouldStopForLowDisk(CameraPolicyHelpers.minStopDiskBytes - 1);
    _lastPolicyReport =
        'Policy probe: ramp=(${ramp.zoom.toStringAsFixed(1)}x @ ${ramp.rate.toStringAsFixed(1)}x/s), '
        'defaultQ=$normQ, lowDiskStart=$canStartLow, lowDiskStop=$mustStopLow';
    _log(_lastPolicyReport);
    notifyListeners();
  }

  void clearLog() {
    if (_disposed) return;
    _events.clear();
    notifyListeners();
  }

  static String fitLabel(int mode) => switch (mode) {
        NvCameraResizeMode.cover => 'Cover',
        NvCameraResizeMode.contain => 'Contain',
        NvCameraResizeMode.fill => 'Fill',
        _ => 'Cover',
      };

  static String mirrorLabel(int mode) => switch (mode) {
        NvCameraMirrorMode.auto => 'Auto',
        NvCameraMirrorMode.always => 'Always',
        NvCameraMirrorMode.never => 'Never',
        _ => 'Auto',
      };

  static String orientationLabel(int lock) => switch (lock) {
        NvCameraOrientationLock.portrait => 'Portrait',
        NvCameraOrientationLock.landscapeLeft => 'Landscape L',
        NvCameraOrientationLock.landscapeRight => 'Landscape R',
        NvCameraOrientationLock.portraitUpsideDown => 'Upside Down',
        _ => 'Auto',
      };

  static String samplingLabel(int mode) => switch (mode) {
        NvImageSampling.nearest => 'Nearest',
        NvImageSampling.linear => 'Linear',
        NvImageSampling.high => 'High',
        _ => 'Auto',
      };

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    ++_sessionOpGen;
    final activeSid = _sessionId;
    _sessionId = 0;
    _registry.removeListener(_onRegistryChanged);
    if (activeSid != 0) {
      unawaited(_registry.releaseTexture(activeSid).catchError((Object _) {}));
    }
    _registry.dispose();
    super.dispose();
  }
}
