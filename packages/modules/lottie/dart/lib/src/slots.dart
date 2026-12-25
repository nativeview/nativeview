import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show Key64;

import 'nv_lottie_format_policy.generated.dart';
import 'props.dart';

/// Unsigned 64-bit `(hi, lo)` comparison identical on Dart VM and JS/WASM.
int lottieCmpU64(int aLo, int aHi, int bLo, int bHi) {
  final ah = aHi & 0xFFFFFFFF;
  final bh = bHi & 0xFFFFFFFF;
  if (ah != bh) return ah < bh ? -1 : 1;
  final al = aLo & 0xFFFFFFFF;
  final bl = bLo & 0xFFFFFFFF;
  return al == bl ? 0 : (al < bl ? -1 : 1);
}

/// Decoded named marker (`cm`, `tm`, `dr`) from a validated `NVLT` v2 asset.
final class LottieMarker {
  const LottieMarker({
    required this.keyLo,
    required this.keyHi,
    required this.time,
    required this.duration,
  });

  final int keyLo;
  final int keyHi;
  final double time;
  final double duration;

  Key64 get key => Key64(keyLo & 0xFFFFFFFF, keyHi & 0xFFFFFFFF);
  double get endFrame => time + (duration > 0.0 ? duration : 0.0);
}

/// O(log M) binary search over a validated `NVLT` v2 asset's sorted marker table using
/// unsigned 64-bit `(hi, lo)` comparison (identical on Dart VM and JS/WASM).
LottieMarker? findMarker(Uint32List words, LottieHeader h, int keyLo, int keyHi) {
  var lo = 0;
  var hi = h.markerCount;
  while (lo < hi) {
    final mid = lo + ((hi - lo) >>> 1);
    final b = h.offMarkers + mid * NvLottieFormatPolicy.lottieMarkerWords;
    final cmp = lottieCmpU64(words[b], words[b + 1], keyLo, keyHi);
    if (cmp == 0) {
      return LottieMarker(
        keyLo: words[b],
        keyHi: words[b + 1],
        time: LottieHeader.bitsToF32(words[b + 2]),
        duration: LottieHeader.bitsToF32(words[b + 3]),
      );
    }
    if (cmp < 0) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  return null;
}

/// Convenience O(log M) lookup for a named marker by string name (`Key64.of(name)`).
LottieMarker? findMarkerByName(Uint32List words, LottieHeader h, String name) {
  final k = Key64.of(name);
  return findMarker(words, h, k.lo, k.hi);
}

/// Validated zero-copy view over a sorted `NVLS` v1 `nv.res.lottie_slots` word slab.
final class LottieSlotOverridesView {
  LottieSlotOverridesView._(this.words, this.count);

  /// Validates and wraps a canonical `NVLS` v1 word slab; returns `null` when malformed.
  static LottieSlotOverridesView? tryParse(Uint32List words) {
    if (words.length < NvLottieFormatPolicy.lottieSlotsHeaderWords) return null;
    if (words[0] != NvLottieFormatPolicy.lottieSlotsMagic ||
        words[1] != NvLottieFormatPolicy.lottieSlotsVersion) {
      return null;
    }
    final count = words[2];
    if (count > NvLottieFormatPolicy.lottieMaxSlotOverrides) return null;
    final expected = NvLottieFormatPolicy.lottieSlotsHeaderWords +
        count * NvLottieFormatPolicy.lottieSlotsEntryWords;
    if (words.length != expected) return null;
    var hasPrev = false;
    var prevLo = 0;
    var prevHi = 0;
    for (var i = 0; i < count; i++) {
      final b = NvLottieFormatPolicy.lottieSlotsHeaderWords +
          i * NvLottieFormatPolicy.lottieSlotsEntryWords;
      final kLo = words[b];
      final kHi = words[b + 1];
      if (hasPrev && lottieCmpU64(kLo, kHi, prevLo, prevHi) <= 0) return null;
      hasPrev = true;
      prevLo = kLo;
      prevHi = kHi;
      if (words[b + 2] > NvLottieFormatPolicy.lottieSlotVec4) return null;
      for (var c = 0; c < 4; c++) {
        if (!LottieHeader.bitsToF32(words[b + 3 + c]).isFinite) return null;
      }
    }
    return LottieSlotOverridesView._(words, count);
  }

  /// Decodes little-endian `NVLS` v1 bytes and validates them; returns `null` when malformed.
  static LottieSlotOverridesView? tryDecode(Uint8List bytes) {
    if (bytes.length < NvLottieFormatPolicy.lottieSlotsHeaderWords * 4 || (bytes.length & 3) != 0) {
      return null;
    }
    final bd = ByteData.sublistView(bytes);
    final n = bytes.length >>> 2;
    final words = Uint32List(n);
    for (var i = 0; i < n; i++) {
      words[i] = bd.getUint32(i * 4, Endian.little);
    }
    return tryParse(words);
  }

  final Uint32List words;
  final int count;

  bool get isEmpty => count == 0;

  /// Zero-alloc O(log N) binary search writing `[v0, v1, v2, v3]` into [out4] when present.
  ///
  /// Returns the slot kind (`>= 0`) when present, or `-1` when absent.
  int lookupInto(int keyLo, int keyHi, Float32List out4) {
    var lo = 0;
    var hi = count;
    while (lo < hi) {
      final mid = lo + ((hi - lo) >>> 1);
      final b = NvLottieFormatPolicy.lottieSlotsHeaderWords +
          mid * NvLottieFormatPolicy.lottieSlotsEntryWords;
      final cmp = lottieCmpU64(words[b], words[b + 1], keyLo, keyHi);
      if (cmp == 0) {
        final valBase = b + 3;
        for (var c = 0; c < 4; c++) {
          out4[c] = LottieHeader.bitsToF32(words[valBase + c]);
        }
        return words[b + 2];
      }
      if (cmp < 0) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return -1;
  }

  /// O(log N) lookup returning `(kind, v0, v1, v2, v3)` for [key], or `null` when absent.
  ({int kind, double v0, double v1, double v2, double v3})? get(Key64 key) {
    var lo = 0;
    var hi = count;
    while (lo < hi) {
      final mid = lo + ((hi - lo) >>> 1);
      final b = NvLottieFormatPolicy.lottieSlotsHeaderWords +
          mid * NvLottieFormatPolicy.lottieSlotsEntryWords;
      final cmp = lottieCmpU64(words[b], words[b + 1], key.lo, key.hi);
      if (cmp == 0) {
        return (
          kind: words[b + 2],
          v0: LottieHeader.bitsToF32(words[b + 3]),
          v1: LottieHeader.bitsToF32(words[b + 4]),
          v2: LottieHeader.bitsToF32(words[b + 5]),
          v3: LottieHeader.bitsToF32(words[b + 6]),
        );
      }
      if (cmp < 0) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return null;
  }

  /// Convenience O(log N) lookup by slot name (`Key64.of(name)`).
  ({int kind, double v0, double v1, double v2, double v3})? getByName(String name) =>
      get(Key64.of(name));
}

/// Builder for canonical sorted `NVLS` v1 [LottieSlotOverridesView] resources.
final class LottieSlotOverridesBuilder {
  final List<(Key64, int, double, double, double, double)> _entries = [];

  static double _finite(double v) => v.isFinite ? v : 0.0;

  void _put(Key64 key, int kind, double v0, double v1, double v2, double v3) {
    final rec = (key, kind, _finite(v0), _finite(v1), _finite(v2), _finite(v3));
    for (var i = 0; i < _entries.length; i++) {
      if (_entries[i].$1 == key) {
        _entries[i] = rec;
        return;
      }
    }
    if (_entries.length < NvLottieFormatPolicy.lottieMaxSlotOverrides) {
      _entries.add(rec);
    }
  }

  /// Overrides a color slot (`LOTTIE_SLOT_COLOR`) using 0..255 RGBA channels.
  LottieSlotOverridesBuilder withColor(String name, int r, int g, int b, [int a = 255]) =>
      withColorKey(Key64.of(name), r, g, b, a);

  /// Overrides a color slot by [Key64] using 0..255 RGBA channels.
  LottieSlotOverridesBuilder withColorKey(Key64 key, int r, int g, int b, [int a = 255]) {
    _put(
      key,
      NvLottieFormatPolicy.lottieSlotColor,
      r.clamp(0, 255) / 255.0,
      g.clamp(0, 255) / 255.0,
      b.clamp(0, 255) / 255.0,
      a.clamp(0, 255) / 255.0,
    );
    return this;
  }

  /// Overrides a 1D scalar slot (`LOTTIE_SLOT_SCALAR`).
  LottieSlotOverridesBuilder withScalar(String name, double value) {
    _put(Key64.of(name), NvLottieFormatPolicy.lottieSlotScalar, value, 0.0, 0.0, 0.0);
    return this;
  }

  /// Overrides a 2D vector slot (`LOTTIE_SLOT_VEC2`).
  LottieSlotOverridesBuilder withVec2(String name, double x, double y) {
    _put(Key64.of(name), NvLottieFormatPolicy.lottieSlotVec2, x, y, 0.0, 0.0);
    return this;
  }

  /// Overrides a 4D vector slot (`LOTTIE_SLOT_VEC4`).
  LottieSlotOverridesBuilder withVec4(String name, double v0, double v1, double v2, double v3) {
    _put(Key64.of(name), NvLottieFormatPolicy.lottieSlotVec4, v0, v1, v2, v3);
    return this;
  }

  /// Builds canonical sorted `NVLS` v1 words.
  Uint32List buildWords() {
    final sorted = List.of(_entries)..sort((a, b) => a.$1.compareTo(b.$1));
    final count = sorted.length;
    final words = Uint32List(
      NvLottieFormatPolicy.lottieSlotsHeaderWords +
          count * NvLottieFormatPolicy.lottieSlotsEntryWords,
    );
    words[0] = NvLottieFormatPolicy.lottieSlotsMagic;
    words[1] = NvLottieFormatPolicy.lottieSlotsVersion;
    words[2] = count;
    words[3] = 0;
    for (var i = 0; i < count; i++) {
      final e = sorted[i];
      final b = NvLottieFormatPolicy.lottieSlotsHeaderWords +
          i * NvLottieFormatPolicy.lottieSlotsEntryWords;
      words[b] = e.$1.lo;
      words[b + 1] = e.$1.hi;
      words[b + 2] = e.$2;
      words[b + 3] = LottieHeader.f32ToBits(e.$3);
      words[b + 4] = LottieHeader.f32ToBits(e.$4);
      words[b + 5] = LottieHeader.f32ToBits(e.$5);
      words[b + 6] = LottieHeader.f32ToBits(e.$6);
    }
    return words;
  }

  /// Builds canonical little-endian `NVLS` v1 bytes.
  Uint8List buildBytes() {
    final words = buildWords();
    final bd = ByteData(words.length * 4);
    for (var i = 0; i < words.length; i++) {
      bd.setUint32(i * 4, words[i], Endian.little);
    }
    return bd.buffer.asUint8List();
  }

  /// Finalizes into a validated [LottieSlotOverridesView].
  LottieSlotOverridesView build() => LottieSlotOverridesView.tryParse(buildWords())!;
}
