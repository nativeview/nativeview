/// Flutter [MethodChannel] bridge implementing [CameraPlatformAdapter] and coordinating native
/// `TextureRegistry` (`SurfaceProducer` on Android, `FlutterTexture` on Darwin) with [DartCameraHost].
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:nativeview_camera_dart/nativeview_camera_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'texture_registry.dart';

final class _ChannelSessionMeta implements SurfaceOwnedSession {
  _ChannelSessionMeta({
    required this.ownerSurfaceId,
    required this.ownerReloadGen,
    this.deviceId = '',
  });

  @override
  final int ownerSurfaceId;
  @override
  final int ownerReloadGen;
  String deviceId;
  bool recordingActive = false;
}

/// Bridges Flutter's `io.github.nativeview.camera/flutter` MethodChannel to [DartCameraHost] while validating
/// synchronous controls against cached session/device/policy state and mapping native
/// `NV_<status>` platform errors back to exact [DirectException] codes.
final class FlutterCameraChannelAdapter implements CameraPlatformAdapter {
  FlutterCameraChannelAdapter({
    required this.textureRegistry,
    MethodChannel? channel,
  }) : _channel = channel ?? const MethodChannel(nvCameraFlutterChannelName) {
    _channel.setMethodCallHandler(_onNativeCallback);
  }

  final FlutterCameraTextureRegistry textureRegistry;
  final MethodChannel _channel;
  CameraEventCallbacks? _events;

  CameraCapabilities _cachedCapabilities = const CameraCapabilities(
    hasCamera: false,
    supportsPhoto: false,
    supportsVideoRecording: false,
    supportsTorch: false,
    supportsMultiCam: false,
    supportsHdr: false,
    supportsRaw: false,
    maxConcurrentSessions: 0,
  );
  CameraPermissionState _cachedCameraPerm = CameraPermissionState.notDetermined;
  CameraPermissionState _cachedAudioPerm = CameraPermissionState.notDetermined;
  List<CameraDeviceInfo> _cachedDevices = const <CameraDeviceInfo>[];
  final Map<String, List<CameraFormatInfo>> _cachedFormats = <String, List<CameraFormatInfo>>{};
  final Map<int, _ChannelSessionMeta> _sessions = <int, _ChannelSessionMeta>{};

  /// Maps a Flutter [PlatformException] (encoding `NV_<status>`) back to an exact [DirectException].
  static DirectException mapPlatformException(PlatformException e) {
    final msg = e.message ?? e.code;
    if (e.code.startsWith('NV_')) {
      final parsed = int.tryParse(e.code.substring(3));
      if (parsed != null) return DirectException(parsed, msg);
    }
    return switch (e.code) {
      'UNAVAILABLE' => DirectException(ModStatus.unsupported.code, msg),
      'PERMISSION_DENIED' => DirectException(ModStatus.permissionDenied.code, msg),
      'INVALID_ARG' => DirectException(ModStatus.invalidArg.code, msg),
      'NOT_FOUND' => DirectException(ModStatus.notFound.code, msg),
      _ => DirectException(ModStatus.ioError.code, msg),
    };
  }

  Future<T?> _invoke<T>(String method, [Map<String, Object?>? args]) async {
    try {
      return await _channel.invokeMethod<T>(method, args);
    } on PlatformException catch (e) {
      throw mapPlatformException(e);
    }
  }

  Future<Map<String, Object?>?> _invokeMap(String method, [Map<String, Object?>? args]) async {
    try {
      return await _channel.invokeMapMethod<String, Object?>(method, args);
    } on PlatformException catch (e) {
      throw mapPlatformException(e);
    }
  }

  Map<String, Object?> _surfaceArgs(NvSurfaceToken surface, [Map<String, Object?> extra = const <String, Object?>{}]) =>
      <String, Object?>{
        'surfaceId': surface.surfaceId,
        'reloadGen': surface.reloadGen,
        ...extra,
      };

  /// Refreshes cached synchronous discovery metadata (capabilities, permissions, devices, formats)
  /// from the native platform plugin.
  Future<void> refreshHardwareState({NvSurfaceToken? surface}) async {
    final tok = surface ?? nvSurfaceToken();
    final raw = await _invokeMap('refreshState', _surfaceArgs(tok));
    if (raw == null) return;
    if (raw['capabilities'] case final Uint8List bytes) {
      _cachedCapabilities = CameraCapabilities.decodeWire(WireReader(bytes));
    }
    if (raw['cameraPermission'] case final int p) {
      _cachedCameraPerm = CameraPermissionState.fromRaw(p);
    }
    if (raw['audioPermission'] case final int a) {
      _cachedAudioPerm = CameraPermissionState.fromRaw(a);
    }
    if (raw['devices'] case final Uint8List devBytes) {
      final r = WireReader(devBytes);
      final n = r.readU32();
      _cachedDevices = List<CameraDeviceInfo>.generate(n, (_) => CameraDeviceInfo.decodeWire(r), growable: false);
    }
    if (raw['formats'] case final Map<Object?, Object?> fmtsMap) {
      _cachedFormats.clear();
      fmtsMap.forEach((k, v) {
        if (k is String && v is Uint8List) {
          final r = WireReader(v);
          final n = r.readU32();
          _cachedFormats[k] = List<CameraFormatInfo>.generate(n, (_) => CameraFormatInfo.decodeWire(r), growable: false);
        }
      });
    }
  }

  Future<Object?> _onNativeCallback(MethodCall call) async {
    final args = (call.arguments as Map<Object?, Object?>?) ?? const <Object?, Object?>{};
    final token = nvSurfaceToken(
      surfaceId: (args['surfaceId'] as int?) ?? 0,
      reloadGen: (args['reloadGen'] as int?) ?? 0,
    );
    switch (call.method) {
      case 'onDeviceListChanged':
        _events?.emitDeviceListChanged();
      case 'onSessionStateChanged':
        final sid = (args['sessionId'] as int?) ?? 0;
        final state = CameraSessionState.fromRaw((args['state'] as int?) ?? 0);
        if (state == CameraSessionState.closed) {
          _sessions.remove(sid);
          textureRegistry.unregister(sid);
        }
        _events?.emitSessionStateChanged(token, sid, state);
      case 'onInterrupted':
        final sid = (args['sessionId'] as int?) ?? 0;
        final reason = CameraInterruptionReason.fromRaw((args['reason'] as int?) ?? 0);
        _events?.emitInterrupted(token, sid, reason);
      case 'onThermalStateChanged':
        final state = CameraThermalState.fromRaw((args['state'] as int?) ?? 0);
        _events?.emitThermalStateChanged(state);
      case 'onRecordingProgress':
        _events?.emitRecordingProgress(
          token,
          (args['sessionId'] as int?) ?? 0,
          (args['durationMs'] as int?) ?? 0,
          (args['bytesWritten'] as int?) ?? 0,
        );
      case 'onError':
        final sid = (args['sessionId'] as int?) ?? 0;
        final code = (args['code'] as int?) ?? 0;
        if (code == CameraErrorCode.diskFull.rawValue) {
          _sessions[sid]?.recordingActive = false;
        }
        _events?.emitError(token, sid, code, (args['message'] as String?) ?? '');
      case 'onBarcodeDetected':
        _events?.emitBarcodeDetected(
          token,
          BarcodeDetected(
            sessionId: (args['sessionId'] as int?) ?? 0,
            format: BarcodeFormat.fromRaw((args['format'] as int?) ?? 0),
            value: (args['value'] as String?) ?? '',
            x: ((args['x'] as num?) ?? 0.0).toDouble(),
            y: ((args['y'] as num?) ?? 0.0).toDouble(),
            width: ((args['width'] as num?) ?? 0.0).toDouble(),
            height: ((args['height'] as num?) ?? 0.0).toDouble(),
          ),
        );
      case 'onTextureGeometryChanged':
        textureRegistry.updateGeometry(
          (args['sessionId'] as int?) ?? 0,
          width: (args['width'] as int?) ?? 0,
          height: (args['height'] as int?) ?? 0,
          orientationDeg: args['orientationDeg'] as int?,
          isMirrored: args['isMirrored'] as bool?,
        );
    }
    return null;
  }

  void _dispatchSyncControl(String method, NvSurfaceToken surface, int sessionId, Map<String, Object?> extra) {
    unawaited(
      _invoke<void>(method, _surfaceArgs(surface, <String, Object?>{'sessionId': sessionId, ...extra}))
          .catchError((Object err) {
        final code = err is DirectException ? err.statusCode : ModStatus.ioError.code;
        final msg = err is DirectException ? err.message : '$method failed: $err';
        _events?.emitError(surface, sessionId, code < 0 ? -code : code, msg);
      }),
    );
  }

  _ChannelSessionMeta _requireSession(NvSurfaceToken surface, int sessionId) =>
      requireSurfaceOwnedSession(_sessions, surface, sessionId);

  CameraDeviceInfo? _deviceOf(_ChannelSessionMeta meta) {
    if (_cachedDevices.isEmpty) return null;
    if (meta.deviceId.isNotEmpty) {
      for (final d in _cachedDevices) {
        if (d.id == meta.deviceId) return d;
      }
    }
    return _cachedDevices.first;
  }

  String _resolveDeviceId(CameraSessionConfig config) {
    if (config.deviceId.isNotEmpty) return config.deviceId;
    for (final d in _cachedDevices) {
      if (d.position == config.position && d.lensKind == config.lensKind) return d.id;
    }
    for (final d in _cachedDevices) {
      if (d.position == config.position) return d.id;
    }
    return _cachedDevices.isNotEmpty ? _cachedDevices.first.id : '';
  }

  @override
  void attachEventCallbacks(CameraEventCallbacks? callbacks) {
    _events = callbacks;
  }

  @override
  CameraCapabilities capabilities(NvSurfaceToken surface) => _cachedCapabilities;

  @override
  CameraPermissionState checkPermission(NvSurfaceToken surface, bool includeAudio) {
    if (includeAudio && _cachedAudioPerm != CameraPermissionState.granted) return _cachedAudioPerm;
    return _cachedCameraPerm;
  }

  @override
  Future<CameraPermissionState> requestPermission(
    NvSurfaceToken surface,
    bool includeAudio, {
    int requestId = 0,
  }) async {
    final raw = await _invoke<int>(
      'requestPermission',
      _surfaceArgs(surface, <String, Object?>{'includeAudio': includeAudio, 'requestId': requestId}),
    );
    final state = CameraPermissionState.fromRaw(raw ?? CameraPermissionState.denied.rawValue);
    if (!includeAudio) {
      _cachedCameraPerm = state;
    } else {
      _cachedAudioPerm = state;
      if (state == CameraPermissionState.granted) _cachedCameraPerm = state;
    }
    return state;
  }

  @override
  List<CameraDeviceInfo> listDevices(NvSurfaceToken surface) => _cachedDevices;

  @override
  List<CameraFormatInfo> listFormats(NvSurfaceToken surface, String deviceId) {
    final list = _cachedFormats[deviceId];
    if (list == null) throw DirectException(ModStatus.notFound.code, 'device $deviceId not found');
    return list;
  }

  @override
  Future<int> openSession(NvSurfaceToken surface, CameraSessionConfig config, {int requestId = 0}) async {
    CameraPolicyHelpers.validateSessionConfig(config);
    final w = WireWriter();
    config.encodeWire(w);
    final resp = await _invokeMap(
      'openSession',
      _surfaceArgs(surface, <String, Object?>{'configWire': w.toBytes(), 'requestId': requestId}),
    );
    final sessionId = resp?['sessionId'];
    if (sessionId is! int || sessionId <= 0) {
      throw DirectException((resp?['status'] as int?) ?? ModStatus.ioError.code, 'openSession failed');
    }
    _sessions[sessionId] = _ChannelSessionMeta(
      ownerSurfaceId: surface.surfaceId,
      ownerReloadGen: surface.reloadGen,
      deviceId: _resolveDeviceId(config),
    );
    if (resp?['textureId'] case final int texId) {
      textureRegistry.register(CameraTextureEntry(
        sessionId: sessionId,
        textureId: texId,
        width: (resp?['width'] as int?) ?? 0,
        height: (resp?['height'] as int?) ?? 0,
        orientationDeg: (resp?['orientationDeg'] as int?) ?? 0,
        isMirrored: (resp?['isMirrored'] as bool?) ?? false,
      ));
    }
    return sessionId;
  }

  @override
  Future<void> configureSession(
    NvSurfaceToken surface,
    int sessionId,
    CameraSessionConfig config, {
    int requestId = 0,
  }) async {
    CameraPolicyHelpers.validateSessionConfig(config);
    final meta = _requireSession(surface, sessionId);
    final w = WireWriter();
    config.encodeWire(w);
    await _invoke<void>(
      'configureSession',
      _surfaceArgs(surface, <String, Object?>{
        'sessionId': sessionId,
        'configWire': w.toBytes(),
        'requestId': requestId,
      }),
    );
    meta.deviceId = _resolveDeviceId(config);
  }

  @override
  void setActive(NvSurfaceToken surface, int sessionId, bool active) {
    _requireSession(surface, sessionId);
    _dispatchSyncControl('setActive', surface, sessionId, <String, Object?>{'active': active});
  }

  @override
  void closeSession(NvSurfaceToken surface, int sessionId) {
    _requireSession(surface, sessionId);
    _sessions.remove(sessionId);
    textureRegistry.unregister(sessionId);
    _dispatchSyncControl('closeSession', surface, sessionId, const <String, Object?>{});
  }

  @override
  void setZoom(NvSurfaceToken surface, int sessionId, double zoom) {
    if (!zoom.isFinite || zoom <= 0) {
      throw DirectException(ModStatus.invalidArg.code, 'zoom must be finite and > 0');
    }
    _requireSession(surface, sessionId);
    _dispatchSyncControl('setZoom', surface, sessionId, <String, Object?>{'zoom': zoom});
  }

  @override
  void setTorch(NvSurfaceToken surface, int sessionId, CameraTorchMode mode) {
    final meta = _requireSession(surface, sessionId);
    final dev = _deviceOf(meta);
    if (dev != null && mode != CameraTorchMode.off && !dev.hasTorch) {
      throw DirectException(ModStatus.unsupported.code, 'device has no torch');
    }
    _dispatchSyncControl('setTorch', surface, sessionId, <String, Object?>{'mode': mode.rawValue});
  }

  @override
  void focusPoint(NvSurfaceToken surface, int sessionId, double x, double y) {
    if (!x.isFinite || !y.isFinite || x < 0 || x > 1 || y < 0 || y > 1) {
      throw DirectException(ModStatus.invalidArg.code, 'focus point out of [0, 1]');
    }
    _requireSession(surface, sessionId);
    _dispatchSyncControl('focusPoint', surface, sessionId, <String, Object?>{'x': x, 'y': y});
  }

  @override
  void setExposureBias(NvSurfaceToken surface, int sessionId, double ev) {
    if (!ev.isFinite) throw DirectException(ModStatus.invalidArg.code, 'exposure bias must be finite');
    _requireSession(surface, sessionId);
    _dispatchSyncControl('setExposureBias', surface, sessionId, <String, Object?>{'ev': ev});
  }

  @override
  void rampZoom(NvSurfaceToken surface, int sessionId, double zoom, double rate) {
    if (!zoom.isFinite || zoom <= 0 || !rate.isFinite || rate <= 0) {
      throw DirectException(ModStatus.invalidArg.code, 'zoom ramp target and rate must be finite and > 0');
    }
    final meta = _requireSession(surface, sessionId);
    if (_deviceOf(meta) case final dev?) {
      CameraPolicyHelpers.validateAndClampZoomRamp(zoom, rate, dev);
    }
    _dispatchSyncControl('rampZoom', surface, sessionId, <String, Object?>{'zoom': zoom, 'rate': rate});
  }

  @override
  void cancelZoomRamp(NvSurfaceToken surface, int sessionId) {
    _requireSession(surface, sessionId);
    _dispatchSyncControl('cancelZoomRamp', surface, sessionId, const <String, Object?>{});
  }

  @override
  void setManualExposure(NvSurfaceToken surface, int sessionId, double iso, int durationNs) {
    if (!iso.isFinite || iso <= 0 || durationNs <= 0) {
      throw DirectException(ModStatus.invalidArg.code, 'manual exposure iso and durationNs must be > 0');
    }
    final meta = _requireSession(surface, sessionId);
    if (_deviceOf(meta) case final dev?) {
      CameraPolicyHelpers.validateAndClampManualExposure(iso, durationNs, dev);
    }
    _dispatchSyncControl('setManualExposure', surface, sessionId, <String, Object?>{'iso': iso, 'durationNs': durationNs});
  }

  @override
  void setWhiteBalance(
    NvSurfaceToken surface,
    int sessionId,
    CameraWhiteBalanceMode mode,
    double temperatureK,
    double tint,
  ) {
    if (!temperatureK.isFinite || !tint.isFinite || (mode == CameraWhiteBalanceMode.manual && temperatureK <= 0)) {
      throw DirectException(ModStatus.invalidArg.code, 'invalid white balance parameters');
    }
    final meta = _requireSession(surface, sessionId);
    if (_deviceOf(meta) case final dev?) {
      CameraPolicyHelpers.validateAndClampWhiteBalance(mode, temperatureK, tint, dev);
    }
    _dispatchSyncControl('setWhiteBalance', surface, sessionId, <String, Object?>{
      'mode': mode.rawValue,
      'temperatureK': temperatureK,
      'tint': tint,
    });
  }

  @override
  void set3aLock(NvSurfaceToken surface, int sessionId, bool lockAf, bool lockAe, bool lockAwb) {
    _requireSession(surface, sessionId);
    _dispatchSyncControl('set3aLock', surface, sessionId, <String, Object?>{
      'lockAf': lockAf,
      'lockAe': lockAe,
      'lockAwb': lockAwb,
    });
  }

  Future<CapturedPhoto> _invokePhotoChannel(
    String method,
    NvSurfaceToken surface,
    int sessionId,
    Uint8List optsWire,
    int requestId,
  ) async {
    _requireSession(surface, sessionId);
    final bytes = await _invoke<Uint8List>(
      method,
      _surfaceArgs(surface, <String, Object?>{
        'sessionId': sessionId,
        'optsWire': optsWire,
        'requestId': requestId,
      }),
    );
    if (bytes == null) throw DirectException(ModStatus.ioError.code, '$method returned null');
    final r = WireReader(bytes);
    final photo = CapturedPhoto.decodeWire(r);
    r.requireEnd();
    return photo;
  }

  @override
  Future<CapturedPhoto> takePhoto(
    NvSurfaceToken surface,
    int sessionId,
    PhotoCaptureOptions opts, {
    int requestId = 0,
  }) async {
    if (opts.quality < 0 || opts.quality > 100) {
      throw DirectException(ModStatus.invalidArg.code, 'photo quality must be 0..=100');
    }
    final w = WireWriter();
    opts.encodeWire(w);
    return _invokePhotoChannel('takePhoto', surface, sessionId, w.toBytes(), requestId);
  }

  @override
  Future<CapturedPhoto> takeSnapshot(
    NvSurfaceToken surface,
    int sessionId,
    SnapshotOptions opts, {
    int requestId = 0,
  }) {
    final w = WireWriter();
    opts.encodeWire(w);
    return _invokePhotoChannel('takeSnapshot', surface, sessionId, w.toBytes(), requestId);
  }

  @override
  Future<void> startRecording(
    NvSurfaceToken surface,
    int sessionId,
    RecordingOptions opts, {
    int requestId = 0,
  }) async {
    final meta = _requireSession(surface, sessionId);
    final w = WireWriter();
    opts.encodeWire(w);
    await _invoke<void>(
      'startRecording',
      _surfaceArgs(surface, <String, Object?>{
        'sessionId': sessionId,
        'optsWire': w.toBytes(),
        'requestId': requestId,
      }),
    );
    meta.recordingActive = true;
  }

  @override
  void pauseRecording(NvSurfaceToken surface, int sessionId) {
    final meta = _requireSession(surface, sessionId);
    if (!meta.recordingActive) throw DirectException(ModStatus.invalidArg.code, 'no active recording');
    _dispatchSyncControl('pauseRecording', surface, sessionId, const <String, Object?>{});
  }

  @override
  void resumeRecording(NvSurfaceToken surface, int sessionId) {
    final meta = _requireSession(surface, sessionId);
    if (!meta.recordingActive) throw DirectException(ModStatus.invalidArg.code, 'no active recording');
    _dispatchSyncControl('resumeRecording', surface, sessionId, const <String, Object?>{});
  }

  @override
  Future<RecordedVideo> stopRecording(NvSurfaceToken surface, int sessionId, {int requestId = 0}) async {
    final meta = _requireSession(surface, sessionId);
    final Uint8List? bytes;
    try {
      bytes = await _invoke<Uint8List>(
        'stopRecording',
        _surfaceArgs(surface, <String, Object?>{'sessionId': sessionId, 'requestId': requestId}),
      );
    } finally {
      meta.recordingActive = false;
    }
    if (bytes == null) throw DirectException(ModStatus.ioError.code, 'stopRecording returned null');
    final r = WireReader(bytes);
    final video = RecordedVideo.decodeWire(r);
    r.requireEnd();
    return video;
  }

  @override
  void onSurfaceTeardown(NvSurfaceToken surface) {
    final owned = _sessions.entries
        .where((e) => e.value.ownerSurfaceId == surface.surfaceId && e.value.ownerReloadGen == surface.reloadGen)
        .map((e) => e.key)
        .toList(growable: false);
    for (final sid in owned) {
      _sessions.remove(sid);
      textureRegistry.unregister(sid);
    }
    unawaited(_invoke<void>('onSurfaceTeardown', _surfaceArgs(surface)).catchError((Object _) {}));
  }

  @override
  void cancel(int requestId) {
    unawaited(_invoke<void>('cancel', <String, Object?>{'requestId': requestId}).catchError((Object _) {}));
  }

  void dispose() {
    _channel.setMethodCallHandler(null);
  }
}
