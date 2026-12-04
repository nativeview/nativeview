import 'dart:async';
import 'dart:collection';
import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'asset_path.dart';

/// Bounded-LRU async `ui.Image` decoder & cache supporting `data:image/png;base64,...`,
/// `data:image/rgba;width=W;height=H;base64,...`, `file://...`, and bundled `asset://<rel>`
/// (`assets/<rel>` in [assetBundle], default [rootBundle]) URIs.
class NvSceneImageCache {
  NvSceneImageCache({this.maxEntries = 128, this.assetBundle}) : assert(maxEntries > 0);

  /// Bundle `asset://` URIs resolve in; `null` uses [rootBundle].
  final AssetBundle? assetBundle;

  static const int maxImageDimension = 16384;
  static const int maxRawRgbaBytes = 64 * 1024 * 1024;

  final int maxEntries;
  final LinkedHashMap<String, ui.Image> _entries = LinkedHashMap<String, ui.Image>();
  final Map<String, ({int gen, Future<ui.Image?> future})> _inFlight =
      <String, ({int gen, Future<ui.Image?> future})>{};
  final LinkedHashSet<String> _failedUris = LinkedHashSet<String>();
  bool _disposed = false;
  int _generation = 0;

  int get length => _entries.length;
  bool containsKey(String uri) => _entries.containsKey(uri);
  bool isInFlight(String uri) => _inFlight.containsKey(uri);

  /// Returns a cached [ui.Image] synchronously if available (updating LRU recency).
  ui.Image? getCached(String uri) {
    final existing = _entries.remove(uri);
    if (existing != null) {
      _entries[uri] = existing;
    }
    return existing;
  }

  /// Synchronously fetches the cached [ui.Image] for [key] or starts one deduplicated async
  /// decode (default: [key] is an image URI; [decode] supplies other sources, e.g. inline encoded
  /// bytes). [decode] is invoked synchronously inside this call when a decode starts, so it may
  /// copy borrowed bytes. [onDecoded] fires once, when the decode that this call started
  /// succeeds, so a per-paint caller never piles up callbacks while a decode is in flight.
  ui.Image? resolveOrRequest(String key, {VoidCallback? onDecoded, Future<ui.Image?> Function()? decode}) {
    if (_disposed || key.isEmpty) return null;
    final cached = getCached(key);
    if (cached != null) return cached;
    if (_failedUris.contains(key) || _inFlight.containsKey(key)) return null;
    final future = load(key, decode: decode);
    if (onDecoded != null) {
      future.then((ui.Image? img) {
        if (img != null && !_disposed && identical(_entries[key], img)) {
          onDecoded();
        }
      });
    }
    return null;
  }

  /// Asynchronously decodes and caches [key] (see [resolveOrRequest]), deduplicating requests.
  Future<ui.Image?> load(String key, {Future<ui.Image?> Function()? decode}) {
    if (_disposed || key.isEmpty) return Future<ui.Image?>.value(null);
    final cached = getCached(key);
    if (cached != null) return Future<ui.Image?>.value(cached);
    final inflight = _inFlight[key];
    if (inflight != null) return inflight.future;

    final gen = ++_generation;
    Future<ui.Image?> pending;
    try {
      pending = (decode ?? () => decodeImageUri(key, assetBundle: assetBundle))();
    } catch (_) {
      _markFailed(key);
      return Future<ui.Image?>.value(null);
    }
    final completer = Completer<ui.Image?>();
    _inFlight[key] = (gen: gen, future: completer.future);
    _decodeAndStore(key, gen, pending, completer);
    return completer.future;
  }

  Future<void> _decodeAndStore(
    String uri,
    int gen,
    Future<ui.Image?> pending,
    Completer<ui.Image?> completer,
  ) async {
    ui.Image? result;
    try {
      final image = await pending;
      final current = !_disposed && _inFlight[uri]?.gen == gen;
      if (!current) {
        image?.dispose();
      } else if (image == null) {
        _markFailed(uri);
      } else {
        _failedUris.remove(uri);
        _insert(uri, image);
        result = image;
      }
    } catch (_) {
      if (!_disposed && _inFlight[uri]?.gen == gen) {
        _markFailed(uri);
      }
    } finally {
      if (_inFlight[uri]?.gen == gen) {
        _inFlight.remove(uri);
      }
      completer.complete(result);
    }
  }

  void _insert(String uri, ui.Image image) {
    final prev = _entries.remove(uri);
    if (prev != null && !identical(prev, image)) {
      prev.dispose();
    }
    while (_entries.length >= maxEntries) {
      final oldestKey = _entries.keys.first;
      final evicted = _entries.remove(oldestKey);
      evicted?.dispose();
    }
    _entries[uri] = image;
  }

  void _markFailed(String uri) {
    if (_failedUris.length >= maxEntries * 2) {
      _failedUris.remove(_failedUris.first);
    }
    _failedUris.add(uri);
  }

  /// Drops [key] (its image is disposed, a recorded failure forgotten, any in-flight decode
  /// invalidated so its completion will be disposed and discarded); no-op when absent.
  void evict(String key) {
    _generation++;
    _entries.remove(key)?.dispose();
    _failedUris.remove(key);
    _inFlight.remove(key);
  }

  /// Trims decoded entries to a fraction of capacity (`maxEntries ~/ 2`, `maxEntries ~/ 4`, `0`)
  /// in response to OS memory pressure ([NvMemoryPressureLevel]), keeping repeated trims idempotent.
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
      final oldestKey = _entries.keys.first;
      final evicted = _entries.remove(oldestKey);
      evicted?.dispose();
    }
  }

  /// Clears all cached [ui.Image] entries, disposes their GPU/memory handles, and invalidates
  /// every in-flight decode so stale completions are disposed and discarded.
  void clear() {
    _generation++;
    for (final img in _entries.values) {
      img.dispose();
    }
    _entries.clear();
    _failedUris.clear();
    _inFlight.clear();
  }

  void dispose() {
    _disposed = true;
    clear();
  }

  /// Decodes `data:image/png;base64,...`, `data:image/rgba;width=W;height=H;base64,...`,
  /// or `file://...` into a Flutter [ui.Image].
  static Future<ui.Image?> decodeImageUri(String rawUri, {AssetBundle? assetBundle}) async {
    final assetRel = NvAssetPath.stripScheme(rawUri);
    if (assetRel != null) return decodeAssetUri(assetRel, assetBundle ?? rootBundle);
    final trimmed = rawUri.trim();
    if (trimmed.isEmpty) return null;
    final lower = trimmed.toLowerCase();

    if (lower.startsWith('data:')) {
      final comma = trimmed.indexOf(',');
      if (comma <= 5 || comma + 1 >= trimmed.length) return null;
      final meta = trimmed.substring(5, comma);
      final payload = trimmed.substring(comma + 1);
      final parts = meta.split(';');
      final mime = parts.first.trim().toLowerCase();

      var isBase64 = false;
      int? rawWidth;
      int? rawHeight;
      for (var i = 1; i < parts.length; i++) {
        final token = parts[i].trim();
        final tokenLower = token.toLowerCase();
        if (tokenLower == 'base64') {
          isBase64 = true;
        } else {
          final eq = token.indexOf('=');
          if (eq > 0) {
            final k = token.substring(0, eq).trim().toLowerCase();
            final v = token.substring(eq + 1).trim();
            if (k == 'width' || k == 'w') {
              rawWidth = int.tryParse(v);
            } else if (k == 'height' || k == 'h') {
              rawHeight = int.tryParse(v);
            }
          }
        }
      }
      if (!isBase64) return null;

      final Uint8List decodedBytes;
      try {
        final cleaned = payload.replaceAll(RegExp(r'\s+'), '');
        if (cleaned.isEmpty) return null;
        decodedBytes = base64.decode(base64.normalize(cleaned));
      } catch (_) {
        return null;
      }

      if (mime == 'image/rgba') {
        final w = rawWidth;
        final h = rawHeight;
        if (w == null || h == null || w <= 0 || h <= 0 || w > maxImageDimension || h > maxImageDimension) {
          return null;
        }
        final expectedBytes = w * h * 4;
        if (expectedBytes <= 0 || expectedBytes > maxRawRgbaBytes || decodedBytes.length != expectedBytes) {
          return null;
        }
        final completer = Completer<ui.Image>();
        ui.decodeImageFromPixels(
          decodedBytes,
          w,
          h,
          ui.PixelFormat.rgba8888,
          completer.complete,
        );
        return completer.future;
      }

      if (mime.startsWith('image/')) {
        return decodeEncodedBytes(decodedBytes);
      }
      return null;
    }

    if (lower.startsWith('file://')) {
      File? file;
      try {
        final parsed = Uri.parse(trimmed);
        if (parsed.isScheme('file')) {
          file = File.fromUri(parsed);
        }
      } catch (_) {
        // Fallback below for unescaped spaces.
      }
      file ??= File(Uri.decodeFull(trimmed.substring(7)));
      if (!await file.exists()) return null;
      final bytes = await file.readAsBytes();
      if (bytes.isEmpty) return null;
      return decodeEncodedBytes(bytes);
    }

    return null;
  }

  /// Decodes the percent-encoded `asset://` payload [rel] from `assets/<rel>` in [bundle] under the
  /// shared nativeview-assets path policy and byte cap (`null` when refused, missing, or
  /// undecodable).
  static Future<ui.Image?> decodeAssetUri(String rel, AssetBundle bundle) async {
    final decoded = NvAssetPath.decodeRelative(rel);
    if (decoded.status != NvAssetPathStatus.ok) return null;
    final ByteData data;
    try {
      data = await bundle.load('${NvAssetPath.bundleDir}${decoded.path}');
    } catch (_) {
      return null;
    }
    if (data.lengthInBytes == 0 || data.lengthInBytes > NvAssetPath.maxBytes) return null;
    return decodeEncodedBytes(data.buffer.asUint8List(data.offsetInBytes, data.lengthInBytes));
  }

  /// Decodes one encoded image (PNG, JPEG, WebP, GIF first frame, … as the engine supports).
  static Future<ui.Image?> decodeEncodedBytes(Uint8List bytes) async {
    if (bytes.isEmpty) return null;
    ui.Codec? codec;
    try {
      codec = await ui.instantiateImageCodec(bytes);
      final frame = await codec.getNextFrame();
      return frame.image;
    } catch (_) {
      return null;
    } finally {
      codec?.dispose();
    }
  }
}
