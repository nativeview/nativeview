/// Validated zero-copy `NvParamOverride` slab helpers for [SceneReader].
library;

import 'dart:typed_data';

import '../codec/key64.dart';
import '../generated/nv_abi_const.generated.dart' show nvParamOverrideKindMax, nvParamOverrideSize;
import 'reader.dart' show SceneErrorKind, SceneException;

/// `u32` words per `NvParamOverride` (32 bytes).
const int paramOverrideWords = nvParamOverrideSize ~/ 4;

/// Decoded per-node parameter override from `NvSceneView::param_overrides`.
final class ParamOverride {
  const ParamOverride({
    required this.nodeId,
    required this.kind,
    required this.key,
    required this.v0,
    required this.v1,
    required this.v2,
    required this.v3,
    required this.rawInt,
  });

  final int nodeId;
  final int kind;
  final Key64 key;
  final double v0, v1, v2, v3;
  final int rawInt;

  int get asInt32 => rawInt.toSigned(32);
}

void validateParamOverrides(Uint32List words) {
  if (words.length % paramOverrideWords != 0) {
    throw SceneException(SceneErrorKind.missingSlab,
        'paramOverrides has ${words.length} words, not a multiple of $paramOverrideWords');
  }
  var prevNode = 0, prevHi = 0, prevLo = 0;
  for (var i = 0; i < words.length; i += paramOverrideWords) {
    final node = words[i];
    final kind = words[i + 1];
    final lo = words[i + 2];
    final hi = words[i + 3];
    if (kind > nvParamOverrideKindMax) {
      throw SceneException(SceneErrorKind.missingSlab, 'param override kind $kind > $nvParamOverrideKindMax');
    }
    if (i > 0) {
      if (node < prevNode || (node == prevNode && (hi < prevHi || (hi == prevHi && lo <= prevLo)))) {
        throw SceneException(SceneErrorKind.missingSlab, 'param overrides not strictly ascending at $node');
      }
    }
    prevNode = node;
    prevHi = hi;
    prevLo = lo;
  }
}

(int, int) paramOverridesRangeIn(Uint32List words, int nodeId) {
  final count = words.length ~/ paramOverrideWords;
  var lo = 0, hi = count;
  while (lo < hi) {
    final mid = (lo + hi) >>> 1;
    if (words[mid * paramOverrideWords] < nodeId) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  final start = lo;
  hi = count;
  while (lo < hi) {
    final mid = (lo + hi) >>> 1;
    if (words[mid * paramOverrideWords] <= nodeId) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  return (start, lo);
}

ParamOverride decodeParamOverrideAt(Uint32List words, Float32List floats, int idx) {
  final b = idx * paramOverrideWords;
  return ParamOverride(
    nodeId: words[b],
    kind: words[b + 1],
    key: Key64(words[b + 2], words[b + 3]),
    v0: floats[b + 4],
    v1: floats[b + 5],
    v2: floats[b + 6],
    v3: floats[b + 7],
    rawInt: words[b + 4],
  );
}
