/// Flutter [MethodChannel] bridge implementing [NvVideoPlatformBackend] to coordinate
/// [NvVideoHost] with native Apple `AVPlayer` / Android `MediaPlayer` platform views.
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:nativeview_flutter/platform_errors.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_dart/web.dart';

/// Optional callback invoked when the native plugin pushes an `onPositionUpdate` message.
typedef NvVideoPositionUpdateCallback = void Function(
  int sessionId,
  int positionMs,
  int? durationMs,
);

/// Optional callback invoked when the native plugin reports an authoritative PiP transition.
typedef NvVideoPipChangedCallback = void Function(
  int sessionId,
  bool active,
  bool rejected,
  int requestGen,
);

/// Default Flutter MethodChannel name for the `nv.video_player` native platform bridge.
const String nvVideoFlutterChannelName = 'io.github.nativeview.video/flutter';

/// Registered Flutter PlatformView type id for `nv.video_player` (`UiKitView` / `AppKitView` / `AndroidView` / `HtmlElementView`).
const String nvVideoPlatformViewType = 'io.github.nativeview.video/platform_view';

const VideoCapabilities _unsupportedVideoCapabilities = VideoCapabilities(
  supported: false,
  supportsHardwareDecode: false,
  supportsExternalTexture: false,
  supportsRateControl: false,
  supportsPip: false,
  reserved0: 0,
  reserved1: 0,
  reserved2: 0,
);

final class _ChannelVideoCache {
  int sourceGen = 0;
  int positionMs = 0;
  int durationMs = 0;
}

/// Bridges [NvVideoHost] over a Flutter [MethodChannel] to native OS video players.
///
/// Capabilities default conservatively to unsupported until [refreshCapabilities] succeeds
/// against a registered native Flutter plugin (or [initialCapabilities] is supplied explicitly).
/// The inbound [MethodChannel] call handler is bound only while callbacks or [onPositionUpdate]
/// are attached, and detaching/disposing never clobbers a newer active backend on the same channel.
final class FlutterVideoChannelBackend implements NvVideoPlatformBackend {
  FlutterVideoChannelBackend({
    MethodChannel? channel,
    VideoCapabilities? initialCapabilities,
    NvVideoPositionUpdateCallback? onPositionUpdate,
    NvVideoPipChangedCallback? onPipChanged,
  })  : _channel = channel ?? const MethodChannel(nvVideoFlutterChannelName),
        _capabilities = initialCapabilities ?? _unsupportedVideoCapabilities,
        _onPositionUpdate = onPositionUpdate,
        _onPipChanged = onPipChanged {
    if (_onPositionUpdate != null || _onPipChanged != null) {
      _bindHandler();
    }
  }

  static final Map<(String, BinaryMessenger), List<FlutterVideoChannelBackend>> _activeHandlers =
      <(String, BinaryMessenger), List<FlutterVideoChannelBackend>>{};

  final MethodChannel _channel;
  VideoCapabilities _capabilities;
  NvVideoPlatformCallbacks? _callbacks;
  NvVideoPositionUpdateCallback? _onPositionUpdate;
  NvVideoPipChangedCallback? _onPipChanged;
  bool _disposed = false;
  final Map<int, _ChannelVideoCache> _cache = <int, _ChannelVideoCache>{};
  final NvViewIdRegistry _viewIds = NvViewIdRegistry();

  (String, BinaryMessenger) get _channelKey => (_channel.name, _channel.binaryMessenger);

  void _bindHandler() {
    if (_disposed) return;
    final key = _channelKey;
    final stack = _activeHandlers.putIfAbsent(key, () => <FlutterVideoChannelBackend>[]);
    stack.removeWhere((b) => identical(b, this));
    stack.add(this);
    _channel.setMethodCallHandler(_onNativeCall);
  }

  void _unbindHandler() {
    final key = _channelKey;
    final stack = _activeHandlers[key];
    if (stack == null) return;
    final wasTop = stack.isNotEmpty && identical(stack.last, this);
    stack.removeWhere((b) => identical(b, this));
    if (stack.isEmpty) {
      _activeHandlers.remove(key);
      if (wasTop) {
        _channel.setMethodCallHandler(null);
      }
    } else if (wasTop) {
      final prev = stack.last;
      prev._channel.setMethodCallHandler(prev._onNativeCall);
    }
  }

  /// Optional live callback invoked on inbound `onPositionUpdate` messages from native hosts.
  NvVideoPositionUpdateCallback? get onPositionUpdate => _onPositionUpdate;

  set onPositionUpdate(NvVideoPositionUpdateCallback? listener) {
    _onPositionUpdate = listener;
    if (listener != null && !_disposed) {
      _bindHandler();
    } else if (_callbacks == null && _onPipChanged == null) {
      _unbindHandler();
    }
  }

  /// Optional live callback invoked on inbound `onPipChanged` messages from native hosts.
  NvVideoPipChangedCallback? get onPipChanged => _onPipChanged;

  set onPipChanged(NvVideoPipChangedCallback? listener) {
    _onPipChanged = listener;
    if (listener != null && !_disposed) {
      _bindHandler();
    } else if (_callbacks == null && _onPositionUpdate == null) {
      _unbindHandler();
    }
  }

  static DirectException mapPlatformException(PlatformException e) => nvMapPlatformException(e);

  static DirectException mapChannelError(Object error) =>
      nvMapChannelError(error, pluginName: 'Video');

  Future<void> refreshCapabilities() async {
    if (_disposed) return;
    try {
      final raw = await _channel.invokeMapMethod<String, Object?>('capabilities');
      if (_disposed) return;
      if (raw == null) {
        _capabilities = _unsupportedVideoCapabilities;
        return;
      }
      _capabilities = VideoCapabilities(
        supported: (raw['supported'] as bool?) ?? false,
        supportsHardwareDecode: (raw['supportsHardwareDecode'] as bool?) ?? false,
        supportsExternalTexture: (raw['supportsExternalTexture'] as bool?) ?? false,
        supportsRateControl: (raw['supportsRateControl'] as bool?) ?? false,
        supportsPip: (raw['supportsPip'] as bool?) ?? false,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );
    } on MissingPluginException catch (e) {
      if (_disposed) return;
      _capabilities = _unsupportedVideoCapabilities;
      throw mapChannelError(e);
    } on PlatformException catch (e) {
      if (_disposed) return;
      throw mapPlatformException(e);
    }
  }

  Future<Object?> _onNativeCall(MethodCall call) async {
    final stack = _activeHandlers[_channelKey];
    if (_disposed || stack == null || stack.isEmpty || !identical(stack.last, this)) {
      return null;
    }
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
        final entry = _cache[sid];
        if (entry == null) {
          return null;
        }
        final hasSourceGen = args.containsKey('sourceGen') && args['sourceGen'] != null;
        if (hasSourceGen && gen != entry.sourceGen) {
          return null;
        }
        final rawPos = (args['positionMs'] as int?) ?? 0;
        final pos = rawPos < 0 ? 0 : rawPos;
        final dur = args['durationMs'] as int?;
        final safeDur = (dur != null && dur > 0) ? dur : null;
        entry.positionMs = pos;
        if (safeDur != null) entry.durationMs = safeDur;
        _onPositionUpdate?.call(sid, pos, safeDur);
      case 'onPipChanged':
        final active = (args['active'] as bool?) ?? false;
        final rejected = (args['rejected'] as bool?) ?? false;
        final reqGen = (args['requestGen'] as int?) ?? 0;
        _callbacks?.onBackendPipChanged(sid, active, rejected, reqGen);
        _onPipChanged?.call(sid, active, rejected, reqGen);
      case 'onError':
        final code = (args['code'] as int?) ?? ModStatus.ioError.code;
        final msg = (args['message'] as String?) ?? 'Video playback failed';
        _callbacks?.onBackendError(sid, gen, code, msg);
    }
    return null;
  }

  void _fireAndForget(
    String method,
    Map<String, Object?> args, {
    bool reportAsPlaybackError = false,
  }) {
    final sid = args['sessionId'];
    final capturedGen =
        (args['sourceGen'] as int?) ?? (sid is int ? (_cache[sid]?.sourceGen ?? 0) : 0);
    unawaited(_channel.invokeMethod<void>(method, args).catchError((Object err) {
      if (!reportAsPlaybackError) return;
      if (sid is int) {
        final mapped = mapChannelError(err);
        _callbacks?.onBackendError(sid, capturedGen, mapped.statusCode, '$method failed: ${mapped.message}');
      }
    }));
  }

  @override
  void attachCallbacks(NvVideoPlatformCallbacks? callbacks) {
    _callbacks = callbacks;
    if (callbacks != null && !_disposed) {
      _bindHandler();
    } else if (_onPositionUpdate == null && _onPipChanged == null) {
      _unbindHandler();
    }
  }

  @override
  VideoCapabilities capabilities() => _capabilities;

  @override
  void createPlayer(int sessionId) {
    _cache[sessionId] = _ChannelVideoCache();
    _fireAndForget(
      'createPlayer',
      <String, Object?>{'sessionId': sessionId},
      reportAsPlaybackError: true,
    );
  }

  @override
  void loadSource(int sessionId, int sourceGen, String uri) {
    final entry = _cache[sessionId];
    if (entry != null) {
      entry.sourceGen = sourceGen;
      entry.positionMs = 0;
      entry.durationMs = 0;
    }
    _fireAndForget(
      'loadSource',
      <String, Object?>{
        'sessionId': sessionId,
        'sourceGen': sourceGen,
        'uri': uri,
      },
      reportAsPlaybackError: true,
    );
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
    _fireAndForget(
      'start',
      <String, Object?>{'sessionId': sessionId},
      reportAsPlaybackError: true,
    );
  }

  @override
  void pause(int sessionId) {
    _fireAndForget(
      'pause',
      <String, Object?>{'sessionId': sessionId},
      reportAsPlaybackError: true,
    );
  }

  @override
  void seekTo(int sessionId, int positionMs) {
    _cache[sessionId]?.positionMs = positionMs;
    _fireAndForget(
      'seekTo',
      <String, Object?>{
        'sessionId': sessionId,
        'positionMs': positionMs,
      },
      reportAsPlaybackError: true,
    );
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
  void setViewPresentation(
    int sessionId, {
    required bool controls,
    required String posterUri,
    required int sampling,
    double positionX = 0.5,
    double positionY = 0.5,
    double viewX = 0.0,
    double viewY = 0.0,
    double viewW = 1.0,
    double viewH = 1.0,
    bool pip = false,
    int pipRequestGen = 0,
  }) {
    _fireAndForget('setViewPresentation', <String, Object?>{
      'sessionId': sessionId,
      'controls': controls,
      'posterUri': posterUri,
      'sampling': sampling,
      'positionX': positionX,
      'positionY': positionY,
      'viewX': viewX,
      'viewY': viewY,
      'viewW': viewW,
      'viewH': viewH,
      'pip': pip,
      'pipRequestGen': pipRequestGen,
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
      'viewId': _viewIds.idFor(viewToken),
      'resizeMode': resizeMode,
    });
  }

  @override
  void detachView(int sessionId, Object viewToken) => _fireAndForget(
        'detachView',
        <String, Object?>{'sessionId': sessionId, 'viewId': _viewIds.takeId(viewToken)},
      );

  @override
  void releasePlayer(int sessionId) {
    _cache.remove(sessionId);
    _fireAndForget('releasePlayer', <String, Object?>{'sessionId': sessionId});
  }

  @override
  void dispose() {
    _disposed = true;
    _unbindHandler();
    _cache.clear();
    _viewIds.clear();
    _callbacks = null;
    _onPositionUpdate = null;
    _onPipChanged = null;
  }
}
