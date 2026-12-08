/// Registry mapping active camera `sessionId`s to Flutter GPU `textureId`s.
library;

import 'dart:async' show unawaited;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// Platform MethodChannel name shared by `NvCameraFlutterPlugin` on Android and Darwin.
const String nvCameraFlutterChannelName = 'io.github.nativeview.camera/flutter';

/// Metadata for one registered external Flutter camera texture.
@immutable
final class CameraTextureEntry {
  const CameraTextureEntry({
    required this.sessionId,
    required this.textureId,
    this.width = 0,
    this.height = 0,
    this.orientationDeg = 0,
    this.isMirrored = false,
  });

  final int sessionId;
  final int textureId;
  final int width;
  final int height;
  final int orientationDeg;
  final bool isMirrored;

  CameraTextureEntry copyWith({
    int? textureId,
    int? width,
    int? height,
    int? orientationDeg,
    bool? isMirrored,
  }) =>
      CameraTextureEntry(
        sessionId: sessionId,
        textureId: textureId ?? this.textureId,
        width: width ?? this.width,
        height: height ?? this.height,
        orientationDeg: orientationDeg ?? this.orientationDeg,
        isMirrored: isMirrored ?? this.isMirrored,
      );

  @override
  bool operator ==(Object other) =>
      other is CameraTextureEntry &&
      other.sessionId == sessionId &&
      other.textureId == textureId &&
      other.width == width &&
      other.height == height &&
      other.orientationDeg == orientationDeg &&
      other.isMirrored == isMirrored;

  @override
  int get hashCode => Object.hash(sessionId, textureId, width, height, orientationDeg, isMirrored);
}

/// Observable mapping from NV camera `sessionId` to Flutter GPU `textureId`.
///
/// Works both with platform plugins (`acquireTexture` / `releaseTexture` over [MethodChannel]) and
/// direct local registration (`register` / `unregister` for FFI bridges or widget tests).
final class FlutterCameraTextureRegistry extends ChangeNotifier {
  FlutterCameraTextureRegistry({MethodChannel? channel})
      : _channel = channel ?? const MethodChannel(nvCameraFlutterChannelName);

  final MethodChannel _channel;
  final Map<int, CameraTextureEntry> _entries = <int, CameraTextureEntry>{};
  final Map<int, int> _acquireGen = <int, int>{};
  final Map<int, int> _inFlightAcquires = <int, int>{};
  final Set<int> _activeSessions = <int>{};
  final Set<int> _untrackedNativeSessions = <int>{};
  bool _disposed = false;

  bool get isDisposed => _disposed;
  CameraTextureEntry? entryFor(int sessionId) => _entries[sessionId];
  int? textureIdFor(int sessionId) => _entries[sessionId]?.textureId;
  int get length => _entries.length;

  @visibleForTesting
  int get debugAcquireGenCount => _acquireGen.length;

  @visibleForTesting
  int get debugInFlightAcquireCount => _inFlightAcquires.length;

  @visibleForTesting
  int get debugActiveSessionCount => _activeSessions.length;

  @visibleForTesting
  int get debugUntrackedNativeSessionCount => _untrackedNativeSessions.length;

  /// Registers or updates a local [CameraTextureEntry] directly and notifies listeners.
  void register(CameraTextureEntry entry) {
    if (_disposed) return;
    _untrackedNativeSessions.remove(entry.sessionId);
    if (_entries[entry.sessionId] == entry) return;
    _entries[entry.sessionId] = entry;
    notifyListeners();
  }

  /// Removes a local entry for [sessionId], invalidates any in-flight acquire, and notifies listeners.
  void unregister(int sessionId) {
    _activeSessions.remove(sessionId);
    if (_disposed) {
      _untrackedNativeSessions.remove(sessionId);
      _entries.remove(sessionId);
      return;
    }
    if (_inFlightAcquires.containsKey(sessionId)) {
      _acquireGen[sessionId] = (_acquireGen[sessionId] ?? 0) + 1;
    } else {
      _acquireGen.remove(sessionId);
      _untrackedNativeSessions.remove(sessionId);
    }
    if (_entries.remove(sessionId) != null) {
      notifyListeners();
    }
  }

  /// Requests a native `TextureRegistry` (`SurfaceProducer` / `FlutterTexture`) binding for [sessionId].
  Future<CameraTextureEntry?> acquireTexture(
    int sessionId, {
    int width = 0,
    int height = 0,
    bool isMirrored = false,
  }) async {
    if (_disposed) return null;
    final token = (_acquireGen[sessionId] ?? 0) + 1;
    _acquireGen[sessionId] = token;
    _inFlightAcquires[sessionId] = (_inFlightAcquires[sessionId] ?? 0) + 1;
    _activeSessions.add(sessionId);
    var shouldReleaseStale = false;
    try {
      final result = await _channel.invokeMapMethod<String, Object?>('acquireTexture', <String, Object?>{
        'sessionId': sessionId,
        'width': width,
        'height': height,
      });
      final texId = result?['textureId'];
      if (texId is! int) {
        if (!_disposed && _acquireGen[sessionId] == token && !_entries.containsKey(sessionId)) {
          _activeSessions.remove(sessionId);
        }
        return null;
      }
      if (_disposed || _acquireGen[sessionId] != token) {
        shouldReleaseStale = _disposed || !_activeSessions.contains(sessionId);
        if (shouldReleaseStale) {
          _untrackedNativeSessions.remove(sessionId);
        } else if (!_entries.containsKey(sessionId)) {
          _untrackedNativeSessions.add(sessionId);
        }
        return null;
      }
      final entry = CameraTextureEntry(
        sessionId: sessionId,
        textureId: texId,
        width: (result?['width'] as int?) ?? width,
        height: (result?['height'] as int?) ?? height,
        orientationDeg: (result?['orientationDeg'] as int?) ?? 0,
        isMirrored: (result?['isMirrored'] as bool?) ?? isMirrored,
      );
      register(entry);
      return entry;
    } catch (_) {
      if (!_disposed && _acquireGen[sessionId] == token && !_entries.containsKey(sessionId)) {
        _activeSessions.remove(sessionId);
      }
      rethrow;
    } finally {
      final remaining = (_inFlightAcquires[sessionId] ?? 1) - 1;
      if (remaining <= 0) {
        _inFlightAcquires.remove(sessionId);
        _acquireGen.remove(sessionId);
        if (!_activeSessions.contains(sessionId) &&
            !_entries.containsKey(sessionId) &&
            _untrackedNativeSessions.remove(sessionId)) {
          shouldReleaseStale = true;
        }
      } else {
        _inFlightAcquires[sessionId] = remaining;
      }
      if (shouldReleaseStale) {
        await _releaseChannelBestEffort(sessionId);
      }
    }
  }

  /// Releases the native texture binding for [sessionId] and removes it from the registry.
  Future<void> releaseTexture(int sessionId) async {
    unregister(sessionId);
    _untrackedNativeSessions.remove(sessionId);
    try {
      await _channel.invokeMethod<void>('releaseTexture', <String, Object?>{'sessionId': sessionId});
    } on MissingPluginException {
      // Headless / test environments without native plugin channel stay clean.
    }
  }

  Future<void> _releaseChannelBestEffort(int sessionId) async {
    try {
      await _channel.invokeMethod<void>('releaseTexture', <String, Object?>{'sessionId': sessionId});
    } on MissingPluginException {
      // Headless / test environments without native plugin channel stay clean.
    } on PlatformException {
      // Post-dispose cleanup must never throw uncaught async exceptions.
    }
  }

  /// Updates frame geometry when the native camera stream reports a resolution/rotation change.
  void updateGeometry(int sessionId, {required int width, required int height, int? orientationDeg, bool? isMirrored}) {
    if (_disposed) return;
    final prev = _entries[sessionId];
    if (prev == null) return;
    register(prev.copyWith(
      width: width,
      height: height,
      orientationDeg: orientationDeg,
      isMirrored: isMirrored,
    ));
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    final activeIds = <int>{..._entries.keys, ..._untrackedNativeSessions};
    _entries.clear();
    _untrackedNativeSessions.clear();
    _acquireGen.clear();
    _inFlightAcquires.clear();
    _activeSessions.clear();
    for (final sid in activeIds) {
      unawaited(_releaseChannelBestEffort(sid));
    }
    super.dispose();
  }
}
