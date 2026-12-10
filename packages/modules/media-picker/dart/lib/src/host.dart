/// Dart Direct-FFI `media-picker` leaf implementing [HybridMediaPickerHost].
library;

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart' show DirectException, ModStatus;

import 'media_picker_hybrid.generated.dart';

/// Pure-Dart [HybridMediaPickerHost] with in-memory session state and pluggable platform
/// callbacks (used by headless Dart tests and bridged by `nativeview_media_picker_flutter`).
final class DartMediaPickerHost extends HybridMediaPickerHost {
  DartMediaPickerHost({
    this.advertisedCapabilities = const MediaPickerCapabilities(
      supportsPhotoPicker: false,
      supportsEmbeddedPicker: false,
      supportsSystemCamera: false,
      supportsVideo: false,
      supportsMultiSelect: false,
      supportsOrderedSelection: false,
      reserved0: 0,
      reserved1: 0,
    ),
    this.onPickMedia,
    this.onCaptureMedia,
  });

  final MediaPickerCapabilities advertisedCapabilities;
  final Future<List<PickedMedia>> Function(MediaPickerOptions opts)? onPickMedia;
  final Future<PickedMedia?> Function(SystemCaptureOptions opts)? onCaptureMedia;

  int _nextPickerId = 1;
  final Map<int, EmbeddedPickerOptions> _sessions = <int, EmbeddedPickerOptions>{};

  @override
  MediaPickerCapabilities capabilities(NvSurfaceToken surface) => advertisedCapabilities;

  @override
  Future<List<PickedMedia>> pickMedia(
    NvSurfaceToken surface,
    MediaPickerOptions opts, {
    int requestId = 0,
  }) async {
    final handler = onPickMedia;
    if (handler == null) {
      throw DirectException(ModStatus.unsupported.code, 'pickMedia unsupported');
    }
    return handler(opts);
  }

  @override
  Future<PickedMedia?> captureMedia(
    NvSurfaceToken surface,
    SystemCaptureOptions opts, {
    int requestId = 0,
  }) async {
    final handler = onCaptureMedia;
    if (handler == null) {
      throw DirectException(ModStatus.unsupported.code, 'captureMedia unsupported');
    }
    return handler(opts);
  }

  @override
  int openEmbedded(NvSurfaceToken surface, EmbeddedPickerOptions opts) {
    if (!advertisedCapabilities.supportsEmbeddedPicker) {
      throw DirectException(ModStatus.unsupported.code, 'openEmbedded unsupported');
    }
    final id = _nextPickerId++;
    _sessions[id] = opts;
    return id;
  }

  @override
  void updateEmbedded(
    NvSurfaceToken surface,
    int pickerId,
    EmbeddedPickerOptions opts,
  ) {
    if (!_sessions.containsKey(pickerId)) {
      throw DirectException(ModStatus.notFound.code, 'picker session not found');
    }
    _sessions[pickerId] = opts;
  }

  @override
  void deselectItems(
    NvSurfaceToken surface,
    int pickerId,
    List<String> assetIds,
  ) {
    if (!_sessions.containsKey(pickerId)) {
      throw DirectException(ModStatus.notFound.code, 'picker session not found');
    }
  }

  @override
  void closeEmbedded(NvSurfaceToken surface, int pickerId) {
    if (_sessions.remove(pickerId) == null) {
      throw DirectException(ModStatus.notFound.code, 'picker session not found');
    }
  }
}
