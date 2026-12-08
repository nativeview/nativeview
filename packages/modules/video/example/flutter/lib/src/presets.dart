import 'package:flutter/material.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_flutter/web.dart';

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
