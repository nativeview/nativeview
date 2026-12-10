/// Bounded LRU cache of rasterized `ui.Image` shader preset frames keyed by
/// `(preset, uniformVersion, quantizedTime, width, height)` with deferred post-frame
/// `ui.Image.dispose()` so in-frame recorded `Picture`s never observe a disposed image.
library;

import 'dart:async';
import 'dart:collection';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show VoidCallback;
import 'package:flutter/scheduler.dart' show SchedulerBinding;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_shader_dart/nativeview_shader_dart.dart';

/// Cache key identifying one rasterized shader frame (includes `sourceHash` and `quantizedScale`
/// so switching custom shaders or DPR never aliases cached surfaces).
typedef NvShaderImageKey = (
  int preset,
  int uniformVersion,
  int quantizedTime,
  int width,
  int height,
  Key64 sourceHash,
  int quantizedScale,
);

/// Bounded-LRU async `ui.Image` cache for `nv.shader` preset rendering.
final class NvShaderImageCache {
  NvShaderImageCache({
    this.maxEntries = 64,
    this.maxInFlightRenders = 16,
  })  : assert(maxEntries > 0, 'maxEntries must be positive'),
        assert(maxInFlightRenders > 0, 'maxInFlightRenders must be positive');

  final int maxEntries;
  final int maxInFlightRenders;

  final LinkedHashMap<NvShaderImageKey, ui.Image> _entries =
      LinkedHashMap<NvShaderImageKey, ui.Image>();
  final Map<NvShaderImageKey, ({int gen, Future<ui.Image?> future})> _inFlight =
      <NvShaderImageKey, ({int gen, Future<ui.Image?> future})>{};

  bool _disposed = false;
  int _generation = 0;
  int _renderCount = 0;

  int get length => _entries.length;
  int get inFlightCount => _inFlight.length;
  int get renderCount => _renderCount;
  bool get isDisposed => _disposed;

  /// Defers `img.dispose()` until after the current Flutter frame finishes rasterizing (falling
  /// back to `scheduleMicrotask` in headless `dart:ui` unit tests with no initialized binding).
  static void deferDisposeImage(ui.Image img) {
    try {
      SchedulerBinding.instance.addPostFrameCallback((_) => img.dispose());
      return;
    } catch (_) {
      // Headless `dart:ui` tests run without `SchedulerBinding`.
    }
    scheduleMicrotask(img.dispose);
  }

  /// Returns a cached [ui.Image] synchronously and promotes it to MRU, or `null` on miss.
  ui.Image? getCached(NvShaderImageKey key) {
    final existing = _entries.remove(key);
    if (existing != null) {
      _entries[key] = existing;
    }
    return existing;
  }

  /// Synchronously fetches the cached [ui.Image] for [key] or starts (or joins) a deduplicated
  /// async pixel render + `ui.decodeImageFromPixels` decode. Invokes [onReady] once when the image
  /// lands in cache — even when attaching to an already in-flight decode.
  ui.Image? resolveOrRequest(
    NvShaderImageKey key, {
    required double timeS,
    NvShaderUniformsView? uniforms,
    VoidCallback? onReady,
  }) {
    if (_disposed) return null;
    final cached = getCached(key);
    if (cached != null) return cached;

    final pending = _inFlight[key];
    if (pending != null) {
      if (onReady != null) {
        pending.future.then((ui.Image? img) {
          if (img != null && !_disposed && identical(_entries[key], img)) {
            onReady();
          }
        });
      }
      return null;
    }
    if (_inFlight.length >= maxInFlightRenders) {
      return null;
    }
    final future = renderAndCache(key, timeS: timeS, uniforms: uniforms);
    if (onReady != null) {
      future.then((ui.Image? img) {
        if (img != null && !_disposed && identical(_entries[key], img)) {
          onReady();
        }
      });
    }
    return null;
  }

  /// Renders [key] into RGBA pixels using [renderShaderPresetRgba], decodes it into a [ui.Image],
  /// inserts it into the LRU cache, and returns the image (or `null` if disposed/invalidated).
  Future<ui.Image?> renderAndCache(
    NvShaderImageKey key, {
    required double timeS,
    NvShaderUniformsView? uniforms,
  }) {
    if (_disposed) return Future<ui.Image?>.value(null);
    final cached = getCached(key);
    if (cached != null) return Future<ui.Image?>.value(cached);
    final existing = _inFlight[key];
    if (existing != null) return existing.future;

    final (preset, _, _, width, height, _, _) = key;
    final pixels = renderShaderPresetRgba(preset, width, height, timeS, uniforms: uniforms);
    if (pixels == null) {
      return Future<ui.Image?>.value(null);
    }
    _renderCount++;
    final gen = ++_generation;
    final decodeCompleter = Completer<ui.Image>();
    ui.decodeImageFromPixels(
      pixels,
      width,
      height,
      ui.PixelFormat.rgba8888,
      decodeCompleter.complete,
    );

    final outCompleter = Completer<ui.Image?>();
    _inFlight[key] = (gen: gen, future: outCompleter.future);
    _storeWhenReady(key, gen, decodeCompleter.future, outCompleter);
    return outCompleter.future;
  }

  /// Waits for all currently in-flight image decodes to settle (useful in tests and prewarming).
  Future<void> drainPending() async {
    if (_inFlight.isEmpty) return;
    final pending = _inFlight.values.map((e) => e.future).toList(growable: false);
    await Future.wait<ui.Image?>(pending);
  }

  Future<void> _storeWhenReady(
    NvShaderImageKey key,
    int gen,
    Future<ui.Image> pending,
    Completer<ui.Image?> completer,
  ) async {
    ui.Image? result;
    try {
      final image = await pending;
      final current = !_disposed && _inFlight[key]?.gen == gen;
      if (!current) {
        image.dispose();
      } else {
        _insert(key, image);
        result = image;
      }
    } catch (_) {
      // Fall through and complete with null.
    } finally {
      if (_inFlight[key]?.gen == gen) {
        _inFlight.remove(key);
      }
      completer.complete(result);
    }
  }

  void _insert(NvShaderImageKey key, ui.Image image) {
    final prev = _entries.remove(key);
    if (prev != null && !identical(prev, image)) {
      deferDisposeImage(prev);
    }
    while (_entries.length >= maxEntries) {
      final oldest = _entries.keys.first;
      final evicted = _entries.remove(oldest);
      if (evicted != null) {
        deferDisposeImage(evicted);
      }
    }
    _entries[key] = image;
  }

  /// Evicts all cached images associated with a retired [uniformVersion] (deferred post-frame disposal).
  void evictUniformVersion(int uniformVersion) {
    if (uniformVersion == 0) return;
    _generation++;
    final toRemove = <NvShaderImageKey>[];
    for (final k in _entries.keys) {
      if (k.$2 == uniformVersion) {
        toRemove.add(k);
      }
    }
    for (final k in toRemove) {
      final evicted = _entries.remove(k);
      if (evicted != null) {
        deferDisposeImage(evicted);
      }
    }
    _inFlight.removeWhere((k, _) => k.$2 == uniformVersion);
  }

  /// Trims cached GPU images in response to OS memory pressure ([NvMemoryPressureLevel]).
  void trimMemory(NvMemoryPressureLevel level) {
    if (_disposed) return;
    switch (level) {
      case NvMemoryPressureLevel.critical:
        clear();
      case NvMemoryPressureLevel.background:
        _evictDownTo(maxEntries ~/ 4);
      case NvMemoryPressureLevel.moderate:
        _evictDownTo(maxEntries ~/ 2);
    }
  }

  void _evictDownTo(int target) {
    while (_entries.length > target) {
      final oldest = _entries.keys.first;
      final evicted = _entries.remove(oldest);
      if (evicted != null) {
        deferDisposeImage(evicted);
      }
    }
  }

  /// Clears every cached [ui.Image] (deferring handle disposal past the active frame) and fences
  /// in-flight decodes.
  void clear() {
    _generation++;
    for (final img in _entries.values) {
      deferDisposeImage(img);
    }
    _entries.clear();
    _inFlight.clear();
  }

  /// Permanently disposes this cache and schedules disposal of every retained [ui.Image].
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    clear();
  }
}
