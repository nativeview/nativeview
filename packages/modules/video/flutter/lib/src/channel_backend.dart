/// Flutter [MethodChannel] bridge implementing [NvVideoPlatformBackend] to coordinate
/// [NvVideoHost] with native Apple `AVPlayer` / Android `MediaPlayer` platform views.
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_dart/nativeview_video_dart.dart';

/// Default Flutter MethodChannel name for the `nv.video_player` native platform bridge.
const String nvVideoFlutterChannelName = 'io.github.nativeview.video/flutter';

/// Registered Flutter PlatformView type id for `nv.video_player` (`UiKitView` / `AndroidView` / `HtmlElementView`).
const String nvVideoPlatformViewType = 'io.github.nativeview.video/platform_view';

final class _ChannelVideoCache {
  int positionMs = 0;
  int durationMs = 0;
}

/// Bridges [NvVideoHost] over a Flutter [MethodChannel] to native OS video players.
final class FlutterVideoChannelBackend implements NvVideoPlatformBackend {
  FlutterVideoChannelBackend({
    MethodChannel? channel,
    VideoCapabilities? initialCapabilities,
  })  : _channel = channel ?? const MethodChannel(nvVideoFlutterChannelName),
        _capabilities = initialCapabilities ??
            const VideoCapabilities(
              supported: true,
              supportsHardwareDecode: true,
              supportsExternalTexture: true,
              supportsRateControl: true,
              supportsPip: false,
              reserved0: 0,
              reserved1: 0,
              reserved2: 0,
            ) {
    _channel.setMethodCallHandler(_onNativeCall);
  }

  final MethodChannel _channel;
  VideoCapabilities _capabilities;
  NvVideoPlatformCallbacks? _callbacks;
  final Map<int, _ChannelVideoCache> _cache = <int, _ChannelVideoCache>{};

  static DirectException mapPlatformException(PlatformException e) {
    final msg = e.message ?? e.code;
    if (e.code.startsWith('NV_')) {
      final parsed = int.tryParse(e.code.substring(3));
      if (parsed != null) return DirectException(parsed, msg);
    }
    return switch (e.code) {
      'UNAVAILABLE' || 'UNSUPPORTED' => DirectException(ModStatus.unsupported.code, msg),
      'PERMISSION_DENIED' => DirectException(ModStatus.permissionDenied.code, msg),
      'INVALID_ARG' => DirectException(ModStatus.invalidArg.code, msg),
      'NOT_FOUND' => DirectException(ModStatus.notFound.code, msg),
      'CANCELLED' => DirectException(ModStatus.cancelled.code, msg),
      _ => DirectException(ModStatus.ioError.code, msg),
    };
  }

  Future<void> refreshCapabilities() async {
    try {
      final raw = await _channel.invokeMapMethod<String, Object?>('capabilities');
      if (raw == null) return;
      _capabilities = VideoCapabilities(
        supported: (raw['supported'] as bool?) ?? true,
        supportsHardwareDecode: (raw['supportsHardwareDecode'] as bool?) ?? true,
        supportsExternalTexture: (raw['supportsExternalTexture'] as bool?) ?? true,
        supportsRateControl: (raw['supportsRateControl'] as bool?) ?? true,
        supportsPip: (raw['supportsPip'] as bool?) ?? false,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );
    } on PlatformException catch (e) {
      throw mapPlatformException(e);
    }
  }

  Future<Object?> _onNativeCall(MethodCall call) async {
    final args = (call.arguments as Map<Object?, Object?>?) ?? const <Object?, Object?>{};
    final sid = (args['sessionId'] as int?) ?? 0;
    final gen = (args['sourceGen'] as int?) ?? 0;
    switch (call.method) {
      case 'onPrepared':
        final dur = (args['durationMs'] as int?) ?? 0;
        final w = (args['width'] as int?) ?? 0;
        final h = (args['height'] as int?) ?? 0;
        _cache[sid]?.durationMs = dur;
        _callbacks?.onBackendPrepared(sid, gen, dur, w, h);
      case 'onCompletion':
        _callbacks?.onBackendCompletion(sid, gen);
      case 'onBufferingStart':
        _callbacks?.onBackendBufferingStart(sid, gen);
      case 'onBufferingEnd':
        _callbacks?.onBackendBufferingEnd(sid, gen);
      case 'onBufferingUpdate':
        final pct = (args['percent'] as int?) ?? 0;
        _callbacks?.onBackendBufferingUpdate(sid, gen, pct);
      case 'onSeekComplete':
        _callbacks?.onBackendSeekComplete(sid, gen);
      case 'onVideoSizeChanged':
        final w = (args['width'] as int?) ?? 0;
        final h = (args['height'] as int?) ?? 0;
        _callbacks?.onBackendVideoSizeChanged(sid, gen, w, h);
      case 'onPositionUpdate':
        final pos = (args['positionMs'] as int?) ?? 0;
        final dur = args['durationMs'] as int?;
        final entry = _cache[sid];
        if (entry != null) {
          entry.positionMs = pos;
          if (dur != null && dur > 0) entry.durationMs = dur;
        }
      case 'onError':
        final code = (args['code'] as int?) ?? ModStatus.ioError.code;
        final msg = (args['message'] as String?) ?? 'Video playback failed';
        _callbacks?.onBackendError(sid, gen, code, msg);
    }
    return null;
  }

  void _fireAndForget(String method, Map<String, Object?> args) {
    unawaited(_channel.invokeMethod<void>(method, args).catchError((Object err) {
      final sid = args['sessionId'];
      final gen = (args['sourceGen'] as int?) ?? 0;
      if (sid is int) {
        final code = err is PlatformException
            ? mapPlatformException(err).statusCode
            : ModStatus.ioError.code;
        _callbacks?.onBackendError(sid, gen, code, '$method failed: $err');
      }
    }));
  }

  @override
  void attachCallbacks(NvVideoPlatformCallbacks? callbacks) {
    _callbacks = callbacks;
  }

  @override
  VideoCapabilities capabilities() => _capabilities;

  @override
  void createPlayer(int sessionId) {
    _cache[sessionId] = _ChannelVideoCache();
    _fireAndForget('createPlayer', <String, Object?>{'sessionId': sessionId});
  }

  @override
  void loadSource(int sessionId, int sourceGen, String uri) {
    final entry = _cache[sessionId];
    if (entry != null) {
      entry.positionMs = 0;
      entry.durationMs = 0;
    }
    _fireAndForget('loadSource', <String, Object?>{
      'sessionId': sessionId,
      'sourceGen': sourceGen,
      'uri': uri,
    });
  }

  @override
  void resetPlayer(int sessionId) {
    final entry = _cache[sessionId];
    if (entry != null) {
      entry.positionMs = 0;
      entry.durationMs = 0;
    }
    _fireAndForget('resetPlayer', <String, Object?>{'sessionId': sessionId});
  }

  @override
  void start(int sessionId) {
    _fireAndForget('start', <String, Object?>{'sessionId': sessionId});
  }

  @override
  void pause(int sessionId) {
    _fireAndForget('pause', <String, Object?>{'sessionId': sessionId});
  }

  @override
  void seekTo(int sessionId, int positionMs) {
    _cache[sessionId]?.positionMs = positionMs;
    _fireAndForget('seekTo', <String, Object?>{
      'sessionId': sessionId,
      'positionMs': positionMs,
    });
  }

  @override
  void setVolume(int sessionId, double effectiveVolume) {
    _fireAndForget('setVolume', <String, Object?>{
      'sessionId': sessionId,
      'volume': effectiveVolume,
    });
  }

  @override
  bool setPlaybackRate(int sessionId, double rate) {
    if (!_capabilities.supportsRateControl) return false;
    _fireAndForget('setPlaybackRate', <String, Object?>{
      'sessionId': sessionId,
      'rate': rate,
    });
    return true;
  }

  @override
  void setResizeMode(int sessionId, int resizeMode) {
    _fireAndForget('setResizeMode', <String, Object?>{
      'sessionId': sessionId,
      'resizeMode': resizeMode,
    });
  }

  @override
  int currentPositionMs(int sessionId) => _cache[sessionId]?.positionMs ?? 0;

  @override
  int durationMs(int sessionId) => _cache[sessionId]?.durationMs ?? 0;

  @override
  void attachView(int sessionId, Object viewToken, {required int resizeMode}) {
    _fireAndForget('attachView', <String, Object?>{
      'sessionId': sessionId,
      'viewId': identityHashCode(viewToken),
      'resizeMode': resizeMode,
    });
  }

  @override
  void detachView(int sessionId, Object viewToken) {
    _fireAndForget('detachView', <String, Object?>{
      'sessionId': sessionId,
      'viewId': identityHashCode(viewToken),
    });
  }

  @override
  void releasePlayer(int sessionId) {
    _cache.remove(sessionId);
    _fireAndForget('releasePlayer', <String, Object?>{'sessionId': sessionId});
  }

  @override
  void dispose() {
    _channel.setMethodCallHandler(null);
    _cache.clear();
    _callbacks = null;
  }
}
