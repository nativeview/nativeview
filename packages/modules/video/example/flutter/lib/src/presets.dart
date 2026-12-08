import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_dart/web.dart';

/// MethodChannel name shared with the native Darwin/Android Flutter video plugin.
const String kVideoShowcaseChannelName = 'io.github.nativeview.video/flutter';

/// Active driver mode selectable in the Flutter video showcase.
enum VideoDriverMode {
  inMemory('In-Memory Driver'),
  methodChannel('Flutter Channel');

  const VideoDriverMode(this.label);

  final String label;
}

/// Safe media URI preset exercised in the showcase.
final class VideoSourcePreset {
  const VideoSourcePreset({
    required this.keyName,
    required this.label,
    required this.uri,
  });

  final String keyName;
  final String label;
  final String uri;
}

/// Built-in media URI presets accepted by [NvVideoUriPolicy].
const List<VideoSourcePreset> kVideoSourcePresets = <VideoSourcePreset>[
  VideoSourcePreset(
    keyName: 'preset-mp4',
    label: 'Clip (HTTPS MP4)',
    uri: 'https://cdn.nativeview.org/demo/intro.mp4',
  ),
  VideoSourcePreset(
    keyName: 'preset-hls',
    label: 'Stream (HTTPS HLS)',
    uri: 'https://cdn.nativeview.org/demo/live.m3u8',
  ),
  VideoSourcePreset(
    keyName: 'preset-file',
    label: 'Local File',
    uri: 'file:///tmp/nativeview-demo.mp4',
  ),
];

/// Supported playback speed choices in the transport toolbar.
const List<double> kSpeedOptions = <double>[0.5, 1.0, 1.5, 2.0];

/// Single-source [NvVideoResizeMode] choices for the stage preview.
final class VideoFitOption {
  const VideoFitOption({
    required this.keyName,
    required this.label,
    required this.mode,
  });

  final String keyName;
  final String label;
  final int mode;
}

const List<VideoFitOption> kVideoFitOptions = <VideoFitOption>[
  VideoFitOption(keyName: 'fit-contain', label: 'Contain', mode: NvVideoResizeMode.contain),
  VideoFitOption(keyName: 'fit-cover', label: 'Cover', mode: NvVideoResizeMode.cover),
  VideoFitOption(keyName: 'fit-fill', label: 'Fill', mode: NvVideoResizeMode.fill),
];

/// Validation rejection probes exercising [NvVideoUriPolicy] and [NvVideoPolicy].
enum VideoValidationProbe {
  javascriptScheme('probe-js', 'Blocked javascript:'),
  dataScheme('probe-data', 'Blocked data:'),
  embeddedNulUri('probe-nul', 'Embedded NUL URI'),
  missingAuthority('probe-no-host', 'Missing Host URI'),
  zeroRate('probe-rate-zero', 'Rate 0.0x'),
  negativeRate('probe-rate-neg', 'Rate -1.0x'),
  nonFiniteVolume('probe-vol-nan', 'NaN Volume');

  const VideoValidationProbe(this.keyName, this.label);

  final String keyName;
  final String label;
}

/// Maps a single-source [NvVideoResizeMode] constant to Flutter's [BoxFit].
BoxFit videoResizeModeToBoxFit(int fitMode) => switch (normalizeVideoResizeMode(fitMode)) {
      NvVideoResizeMode.cover => BoxFit.cover,
      NvVideoResizeMode.fill => BoxFit.fill,
      _ => BoxFit.contain,
    };

/// Human-readable label for a [NvVideoResizeMode] constant.
String videoResizeModeLabel(int fitMode) => switch (normalizeVideoResizeMode(fitMode)) {
      NvVideoResizeMode.cover => 'Cover',
      NvVideoResizeMode.fill => 'Fill',
      _ => 'Contain',
    };

/// Human-readable label for a [VideoPlaybackState].
String formatPlaybackState(VideoPlaybackState state) => switch (state) {
      VideoPlaybackState.idle => 'Idle',
      VideoPlaybackState.loading => 'Loading',
      VideoPlaybackState.ready => 'Ready',
      VideoPlaybackState.playing => 'Playing',
      VideoPlaybackState.paused => 'Paused',
      VideoPlaybackState.buffering => 'Buffering',
      VideoPlaybackState.ended => 'Ended',
      VideoPlaybackState.failed => 'Failed',
    };

/// Formats milliseconds into `mm:ss.d`.
String formatDurationMs(int ms) {
  final clamped = ms < 0 ? 0 : ms;
  final totalSeconds = clamped ~/ 1000;
  final tenths = (clamped % 1000) ~/ 100;
  final minutes = (totalSeconds ~/ 60).toString().padLeft(2, '0');
  final seconds = (totalSeconds % 60).toString().padLeft(2, '0');
  return '$minutes:$seconds.$tenths';
}

/// Formats [DirectException] and platform errors into structured status text.
String formatVideoError(Object error) {
  if (error is DirectException) {
    return 'Error (${error.statusCode}): ${error.message}';
  }
  return error.toString();
}

/// Deterministic offline [InMemoryVideoBackend] that optionally prepares newly loaded sources
/// immediately so interactive UI controls and widget tests require zero network or timers.
final class ShowcaseMemoryVideoBackend extends InMemoryVideoBackend {
  ShowcaseMemoryVideoBackend({
    this.autoPrepare = true,
    this.defaultDurationMs = 120000,
    this.defaultWidth = 1920,
    this.defaultHeight = 1080,
    super.supportsRateControl,
    super.autoCompleteSeek,
  });

  final bool autoPrepare;
  final int defaultDurationMs;
  final int defaultWidth;
  final int defaultHeight;

  @override
  void loadSource(int sessionId, int sourceGen, String uri) {
    super.loadSource(sessionId, sourceGen, uri);
    if (autoPrepare) {
      simulatePrepared(
        sessionId,
        durationMs: defaultDurationMs,
        width: defaultWidth,
        height: defaultHeight,
        sourceGen: sourceGen,
      );
      simulateBufferingUpdate(sessionId, 35, sourceGen: sourceGen);
    }
  }
}

final class _ChannelSessionCache {
  int sourceGen = 0;
  int positionMs = 0;
  int durationMs = 0;
}

/// Web-safe (zero `dart:ffi`) Flutter [MethodChannel] bridge implementing [NvVideoPlatformBackend]
/// for `io.github.nativeview.video/flutter`.
final class WebSafeVideoChannelBackend implements NvVideoPlatformBackend {
  WebSafeVideoChannelBackend({
    MethodChannel? channel,
    VideoCapabilities? initialCapabilities,
  })  : _channel = channel ?? const MethodChannel(kVideoShowcaseChannelName),
        _capabilities = initialCapabilities ?? _unsupportedCaps {
    _channel.setMethodCallHandler(_onNativeCall);
  }

  static const VideoCapabilities _unsupportedCaps = VideoCapabilities(
    supported: false,
    supportsHardwareDecode: false,
    supportsExternalTexture: false,
    supportsRateControl: false,
    supportsPip: false,
    reserved0: 0,
    reserved1: 0,
    reserved2: 0,
  );

  final MethodChannel _channel;
  VideoCapabilities _capabilities;
  NvVideoPlatformCallbacks? _callbacks;
  final Map<int, _ChannelSessionCache> _cache = <int, _ChannelSessionCache>{};

  Future<void> refreshCapabilities() async {
    try {
      final raw = await _channel.invokeMapMethod<String, Object?>('capabilities');
      if (raw == null) {
        _capabilities = _unsupportedCaps;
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
    } on MissingPluginException {
      _capabilities = _unsupportedCaps;
      throw DirectException(
        ModStatus.unsupported.code,
        'Native Video Flutter plugin is not registered on this platform',
      );
    } on PlatformException catch (e) {
      throw DirectException(
        ModStatus.ioError.code,
        e.message ?? 'Video channel error (${e.code})',
      );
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
        _callbacks?.onBackendBufferingUpdate(sid, gen, (args['percent'] as int?) ?? 0);
      case 'onSeekComplete':
        _callbacks?.onBackendSeekComplete(sid, gen);
      case 'onVideoSizeChanged':
        _callbacks?.onBackendVideoSizeChanged(
          sid,
          gen,
          (args['width'] as int?) ?? 0,
          (args['height'] as int?) ?? 0,
        );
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

  void _fireAndForget(
    String method,
    Map<String, Object?> args, {
    bool reportPlaybackError = false,
  }) {
    final sid = args['sessionId'];
    final capturedGen =
        (args['sourceGen'] as int?) ?? (sid is int ? (_cache[sid]?.sourceGen ?? 0) : 0);
    unawaited(_channel.invokeMethod<void>(method, args).catchError((Object err) {
      if (!reportPlaybackError || sid is! int) return;
      final code = err is MissingPluginException ? ModStatus.unsupported.code : ModStatus.ioError.code;
      _callbacks?.onBackendError(sid, capturedGen, code, '$method failed: $err');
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
    _cache[sessionId] = _ChannelSessionCache();
    _fireAndForget('createPlayer', <String, Object?>{'sessionId': sessionId}, reportPlaybackError: true);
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
      <String, Object?>{'sessionId': sessionId, 'sourceGen': sourceGen, 'uri': uri},
      reportPlaybackError: true,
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
  void start(int sessionId) =>
      _fireAndForget('start', <String, Object?>{'sessionId': sessionId}, reportPlaybackError: true);

  @override
  void pause(int sessionId) =>
      _fireAndForget('pause', <String, Object?>{'sessionId': sessionId}, reportPlaybackError: true);

  @override
  void seekTo(int sessionId, int positionMs) {
    _cache[sessionId]?.positionMs = positionMs;
    _fireAndForget(
      'seekTo',
      <String, Object?>{'sessionId': sessionId, 'positionMs': positionMs},
      reportPlaybackError: true,
    );
  }

  @override
  void setVolume(int sessionId, double effectiveVolume) =>
      _fireAndForget('setVolume', <String, Object?>{'sessionId': sessionId, 'volume': effectiveVolume});

  @override
  bool setPlaybackRate(int sessionId, double rate) {
    if (!_capabilities.supportsRateControl) return false;
    _fireAndForget('setPlaybackRate', <String, Object?>{'sessionId': sessionId, 'rate': rate});
    return true;
  }

  @override
  void setResizeMode(int sessionId, int resizeMode) => _fireAndForget(
        'setResizeMode',
        <String, Object?>{'sessionId': sessionId, 'resizeMode': resizeMode},
      );

  @override
  void setViewPresentation(
    int sessionId, {
    required bool controls,
    required String posterUri,
    required int sampling,
  }) =>
      _fireAndForget('setViewPresentation', <String, Object?>{
        'sessionId': sessionId,
        'controls': controls,
        'posterUri': posterUri,
        'sampling': sampling,
      });

  @override
  int currentPositionMs(int sessionId) => _cache[sessionId]?.positionMs ?? 0;

  @override
  int durationMs(int sessionId) => _cache[sessionId]?.durationMs ?? 0;

  @override
  void attachView(int sessionId, Object viewToken, {required int resizeMode}) {}

  @override
  void detachView(int sessionId, Object viewToken) {}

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
