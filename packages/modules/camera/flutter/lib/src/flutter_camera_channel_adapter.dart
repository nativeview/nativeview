/// Flutter [MethodChannel] bridge implementing [CameraPlatformAdapter] and coordinating native
/// `TextureRegistry` (`SurfaceProducer` on Android, `FlutterTexture` on Darwin) with [DartCameraHost].
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:nve_camera/nve_camera.dart';
import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';

import 'camera_texture_registry.dart';

/// Bridges Flutter's `dev.nve.camera/flutter` MethodChannel to [DartCameraHost] while delegating
/// synchronous capability/device snapshots from cached native updates and forwarding all L4
/// controls/captures to the native Android (`AndroidCameraHost`) or Darwin (`NveCameraAppleCore`)
/// plugin with zero duplicate capture logic.
final class FlutterCameraChannelAdapter implements CameraPlatformAdapter {
  FlutterCameraChannelAdapter({
    required this.textureRegistry,
    MethodChannel? channel,
  }) : _channel = channel ?? const MethodChannel(nveCameraFlutterChannelName) {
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
  final Map<int, int> _sessionSurfaceOwners = <int, int>{};

  /// Refreshes cached synchronous discovery metadata (capabilities, permissions, devices, formats)
  /// from the native platform plugin.
  Future<void> refreshHardwareState() async {
    final raw = await _channel.invokeMapMethod<String, Object?>('refreshState');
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
    final surfaceId = (args['surfaceId'] as int?) ?? 0;
    final token = nveSurfaceToken(surfaceId: surfaceId);
    switch (call.method) {
      case 'onDeviceListChanged':
        _events?.emitDeviceListChanged();
      case 'onSessionStateChanged':
        final sid = (args['sessionId'] as int?) ?? 0;
        final state = CameraSessionState.fromRaw((args['state'] as int?) ?? 0);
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
        _events?.emitError(
          token,
          (args['sessionId'] as int?) ?? 0,
          (args['code'] as int?) ?? 0,
          (args['message'] as String?) ?? '',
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

  void _fireAndForget(String method, Map<String, Object?> args) {
    unawaited(_channel.invokeMethod<void>(method, args).catchError((Object _) {}));
  }

  @override
  void attachEventCallbacks(CameraEventCallbacks? callbacks) {
    _events = callbacks;
  }

  @override
  CameraCapabilities capabilities(NveSurfaceToken surface) => _cachedCapabilities;

  @override
  CameraPermissionState checkPermission(NveSurfaceToken surface, bool includeAudio) {
    if (includeAudio && _cachedAudioPerm != CameraPermissionState.granted) return _cachedAudioPerm;
    return _cachedCameraPerm;
  }

  @override
  Future<CameraPermissionState> requestPermission(
    NveSurfaceToken surface,
    bool includeAudio, {
    int requestId = 0,
  }) async {
    final raw = await _channel.invokeMethod<int>('requestPermission', <String, Object?>{
      'surfaceId': surface.surfaceId,
      'includeAudio': includeAudio,
    });
    final state = CameraPermissionState.fromRaw(raw ?? CameraPermissionState.denied.rawValue);
    _cachedCameraPerm = state;
    if (includeAudio) _cachedAudioPerm = state;
    return state;
  }

  @override
  List<CameraDeviceInfo> listDevices(NveSurfaceToken surface) => _cachedDevices;

  @override
  List<CameraFormatInfo> listFormats(NveSurfaceToken surface, String deviceId) {
    final list = _cachedFormats[deviceId];
    if (list == null) throw DirectException(ModStatus.notFound.code, 'device $deviceId not found');
    return list;
  }

  @override
  Future<int> openSession(NveSurfaceToken surface, CameraSessionConfig config, {int requestId = 0}) async {
    final w = WireWriter();
    config.encodeWire(w);
    final resp = await _channel.invokeMapMethod<String, Object?>('openSession', <String, Object?>{
      'surfaceId': surface.surfaceId,
      'configWire': w.toBytes(),
    });
    final sessionId = resp?['sessionId'];
    if (sessionId is! int || sessionId <= 0) {
      throw DirectException((resp?['status'] as int?) ?? ModStatus.ioError.code, 'openSession failed');
    }
    _sessionSurfaceOwners[sessionId] = surface.surfaceId;
    if (resp?['textureId'] case final int texId) {
      textureRegistry.register(CameraTextureEntry(
        sessionId: sessionId,
        textureId: texId,
        width: (resp?['width'] as int?) ?? 0,
        height: (resp?['height'] as int?) ?? 0,
        isMirrored: (resp?['isMirrored'] as bool?) ?? false,
      ));
    }
    return sessionId;
  }

  @override
  Future<void> configureSession(
    NveSurfaceToken surface,
    int sessionId,
    CameraSessionConfig config, {
    int requestId = 0,
  }) async {
    final w = WireWriter();
    config.encodeWire(w);
    await _channel.invokeMethod<void>('configureSession', <String, Object?>{
      'surfaceId': surface.surfaceId,
      'sessionId': sessionId,
      'configWire': w.toBytes(),
    });
  }

  @override
  void setActive(NveSurfaceToken surface, int sessionId, bool active) =>
      _fireAndForget('setActive', <String, Object?>{'sessionId': sessionId, 'active': active});

  @override
  void closeSession(NveSurfaceToken surface, int sessionId) {
    _sessionSurfaceOwners.remove(sessionId);
    textureRegistry.unregister(sessionId);
    _fireAndForget('closeSession', <String, Object?>{'sessionId': sessionId});
  }

  @override
  void setZoom(NveSurfaceToken surface, int sessionId, double zoom) =>
      _fireAndForget('setZoom', <String, Object?>{'sessionId': sessionId, 'zoom': zoom});

  @override
  void setTorch(NveSurfaceToken surface, int sessionId, CameraTorchMode mode) =>
      _fireAndForget('setTorch', <String, Object?>{'sessionId': sessionId, 'mode': mode.rawValue});

  @override
  void focusPoint(NveSurfaceToken surface, int sessionId, double x, double y) =>
      _fireAndForget('focusPoint', <String, Object?>{'sessionId': sessionId, 'x': x, 'y': y});

  @override
  void setExposureBias(NveSurfaceToken surface, int sessionId, double ev) =>
      _fireAndForget('setExposureBias', <String, Object?>{'sessionId': sessionId, 'ev': ev});

  @override
  void rampZoom(NveSurfaceToken surface, int sessionId, double zoom, double rate) =>
      _fireAndForget('rampZoom', <String, Object?>{'sessionId': sessionId, 'zoom': zoom, 'rate': rate});

  @override
  void cancelZoomRamp(NveSurfaceToken surface, int sessionId) =>
      _fireAndForget('cancelZoomRamp', <String, Object?>{'sessionId': sessionId});

  @override
  void setManualExposure(NveSurfaceToken surface, int sessionId, double iso, int durationNs) =>
      _fireAndForget('setManualExposure', <String, Object?>{
        'sessionId': sessionId,
        'iso': iso,
        'durationNs': durationNs,
      });

  @override
  void setWhiteBalance(
    NveSurfaceToken surface,
    int sessionId,
    CameraWhiteBalanceMode mode,
    double temperatureK,
    double tint,
  ) =>
      _fireAndForget('setWhiteBalance', <String, Object?>{
        'sessionId': sessionId,
        'mode': mode.rawValue,
        'temperatureK': temperatureK,
        'tint': tint,
      });

  @override
  void set3aLock(NveSurfaceToken surface, int sessionId, bool lockAf, bool lockAe, bool lockAwb) =>
      _fireAndForget('set3aLock', <String, Object?>{
        'sessionId': sessionId,
        'lockAf': lockAf,
        'lockAe': lockAe,
        'lockAwb': lockAwb,
      });

  @override
  Future<CapturedPhoto> takePhoto(
    NveSurfaceToken surface,
    int sessionId,
    PhotoCaptureOptions opts, {
    int requestId = 0,
  }) async {
    final w = WireWriter();
    opts.encodeWire(w);
    final bytes = await _channel.invokeMethod<Uint8List>('takePhoto', <String, Object?>{
      'sessionId': sessionId,
      'optsWire': w.toBytes(),
    });
    if (bytes == null) throw DirectException(ModStatus.ioError.code, 'takePhoto returned null');
    final r = WireReader(bytes);
    final photo = CapturedPhoto.decodeWire(r);
    r.requireEnd();
    return photo;
  }

  @override
  Future<void> startRecording(
    NveSurfaceToken surface,
    int sessionId,
    RecordingOptions opts, {
    int requestId = 0,
  }) async {
    final w = WireWriter();
    opts.encodeWire(w);
    await _channel.invokeMethod<void>('startRecording', <String, Object?>{
      'sessionId': sessionId,
      'optsWire': w.toBytes(),
    });
  }

  @override
  void pauseRecording(NveSurfaceToken surface, int sessionId) =>
      _fireAndForget('pauseRecording', <String, Object?>{'sessionId': sessionId});

  @override
  void resumeRecording(NveSurfaceToken surface, int sessionId) =>
      _fireAndForget('resumeRecording', <String, Object?>{'sessionId': sessionId});

  @override
  Future<RecordedVideo> stopRecording(NveSurfaceToken surface, int sessionId, {int requestId = 0}) async {
    final bytes = await _channel.invokeMethod<Uint8List>('stopRecording', <String, Object?>{'sessionId': sessionId});
    if (bytes == null) throw DirectException(ModStatus.ioError.code, 'stopRecording returned null');
    final r = WireReader(bytes);
    final video = RecordedVideo.decodeWire(r);
    r.requireEnd();
    return video;
  }

  @override
  void onSurfaceTeardown(NveSurfaceToken surface) {
    final owned = _sessionSurfaceOwners.entries
        .where((e) => e.value == surface.surfaceId)
        .map((e) => e.key)
        .toList(growable: false);
    for (final sid in owned) {
      _sessionSurfaceOwners.remove(sid);
      textureRegistry.unregister(sid);
    }
    _fireAndForget('onSurfaceTeardown', <String, Object?>{'surfaceId': surface.surfaceId});
  }

  @override
  void cancel(int requestId) => _fireAndForget('cancel', <String, Object?>{'requestId': requestId});

  void dispose() {
    _channel.setMethodCallHandler(null);
  }
}
