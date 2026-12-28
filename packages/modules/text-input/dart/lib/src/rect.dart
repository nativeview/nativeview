/// Pure-Dart `nv.text_input` caret/selection bounding-rect value type, payload codec, clipping,
/// and per-field generation/dedup tracker for `TextInputTable.eventSelectionRect` (VM + `dart2js`).
library;

import 'dart:typed_data';

import 'nv_text_input_selection_policy.generated.dart';

final ByteData _f32Scratch = ByteData(4);

int _f32ToBits(double v) {
  final clean = v.isFinite ? v : 0.0;
  _f32Scratch.setFloat32(0, clean, Endian.little);
  return _f32Scratch.getUint32(0, Endian.little);
}

double _bitsToF32(int bits) {
  _f32Scratch.setUint32(0, bits & 0xFFFFFFFF, Endian.little);
  return _f32Scratch.getFloat32(0, Endian.little);
}

/// Surface-space caret or selection bounding rectangle (`TextInputTable.eventSelectionRect = 6`).
final class NvTextSelectionRect {
  const NvTextSelectionRect({
    required this.x,
    required this.y,
    required this.width,
    required this.height,
    this.isRange = false,
    this.clipped = false,
    this.rtl = false,
    this.composing = false,
    this.queryGen = 0,
  });

  final double x;
  final double y;
  final double width;
  final double height;
  final bool isRange;
  final bool clipped;
  final bool rtl;
  final bool composing;
  final int queryGen;

  static bool isLiveQuery(int queryStart, [int queryGen = 0]) =>
      (queryGen & 0xFFFFFFFF) == 0 ||
      (queryStart & 0xFFFFFFFF) == NvTextInputSelectionPolicy.textInputRectQueryLive;

  List<int> toPayload() => encodeTextInputSelectionRectPayload(this);

  @override
  bool operator ==(Object other) =>
      other is NvTextSelectionRect &&
      _f32ToBits(other.x) == _f32ToBits(x) &&
      _f32ToBits(other.y) == _f32ToBits(y) &&
      _f32ToBits(other.width) == _f32ToBits(width) &&
      _f32ToBits(other.height) == _f32ToBits(height) &&
      other.isRange == isRange &&
      other.clipped == clipped &&
      other.rtl == rtl &&
      other.composing == composing &&
      (other.queryGen & 0xFFFFFFFF) == (queryGen & 0xFFFFFFFF);

  @override
  int get hashCode => Object.hash(
        _f32ToBits(x),
        _f32ToBits(y),
        _f32ToBits(width),
        _f32ToBits(height),
        isRange,
        clipped,
        rtl,
        composing,
        queryGen & 0xFFFFFFFF,
      );
}

/// Encodes [rect] into the 6-word inline `NvEvent` payload inside pre-allocated [out].
void encodeTextInputSelectionRectPayloadInto(NvTextSelectionRect rect, List<int> out) {
  var flags = NvTextInputSelectionPolicy.textInputRectFlagPresent;
  if (rect.isRange) flags |= NvTextInputSelectionPolicy.textInputRectFlagRange;
  if (rect.clipped) flags |= NvTextInputSelectionPolicy.textInputRectFlagClipped;
  if (rect.rtl) flags |= NvTextInputSelectionPolicy.textInputRectFlagRtl;
  if (rect.composing) flags |= NvTextInputSelectionPolicy.textInputRectFlagComposing;
  out[0] = _f32ToBits(rect.x);
  out[1] = _f32ToBits(rect.y);
  out[2] = _f32ToBits(rect.width > 0.0 ? rect.width : 0.0);
  out[3] = _f32ToBits(rect.height > 0.0 ? rect.height : 0.0);
  out[4] = flags;
  out[5] = rect.queryGen & 0xFFFFFFFF;
}

/// Encodes [rect] into a new 6-word inline `NvEvent` payload (`[xBits, yBits, wBits, hBits, flags, queryGen]`).
List<int> encodeTextInputSelectionRectPayload(NvTextSelectionRect rect) {
  final out = List<int>.filled(6, 0);
  encodeTextInputSelectionRectPayloadInto(rect, out);
  return out;
}

/// Decodes a 6-word inline `SelectionRect` payload, returning `null` if absent or non-finite.
NvTextSelectionRect? decodeTextInputSelectionRectPayload(List<int>? payload) {
  if (payload == null || payload.length < 6) return null;
  final flags = payload[4] & 0xFFFFFFFF;
  if ((flags & NvTextInputSelectionPolicy.textInputRectFlagPresent) == 0) return null;
  final x = _bitsToF32(payload[0]);
  final y = _bitsToF32(payload[1]);
  final w = _bitsToF32(payload[2]);
  final h = _bitsToF32(payload[3]);
  if (!x.isFinite || !y.isFinite || !w.isFinite || !h.isFinite || w < 0.0 || h < 0.0) return null;
  return NvTextSelectionRect(
    x: x,
    y: y,
    width: w,
    height: h,
    isRange: (flags & NvTextInputSelectionPolicy.textInputRectFlagRange) != 0,
    clipped: (flags & NvTextInputSelectionPolicy.textInputRectFlagClipped) != 0,
    rtl: (flags & NvTextInputSelectionPolicy.textInputRectFlagRtl) != 0,
    composing: (flags & NvTextInputSelectionPolicy.textInputRectFlagComposing) != 0,
    queryGen: payload[5] & 0xFFFFFFFF,
  );
}

/// Clips a raw surface-space box against the field's surface viewport and sets `clipped` metadata.
NvTextSelectionRect finalizeTextInputSelectionRect({
  required double rx,
  required double ry,
  required double rw,
  required double rh,
  required double fx,
  required double fy,
  required double fw,
  required double fh,
  required bool isRange,
  required bool rtl,
  required bool composing,
  required int queryGen,
}) {
  final fx1 = fx + (fw > 0.0 ? fw : 0.0);
  final fy1 = fy + (fh > 0.0 ? fh : 0.0);
  final rx1 = rx + (rw > 0.0 ? rw : 0.0);
  final ry1 = ry + (rh > 0.0 ? rh : 0.0);
  final clipped = rx < fx - 0.5 || rx1 > fx1 + 0.5 || ry < fy - 0.5 || ry1 > fy1 + 0.5;
  final cx0 = rx.clamp(fx, fx1).toDouble();
  final cy0 = ry.clamp(fy, fy1).toDouble();
  final cx1 = rx1.clamp(fx, fx1).toDouble();
  final cy1 = ry1.clamp(fy, fy1).toDouble();
  final w = isRange ? (cx1 - cx0).clamp(0.0, double.infinity).toDouble() : (rw > 2.0 ? rw : 2.0);
  final h = (cy1 - cy0) > (isRange ? 0.0 : (rh > 1.0 ? rh : 1.0))
      ? (cy1 - cy0)
      : (isRange ? 0.0 : (rh > 1.0 ? rh : 1.0));
  return NvTextSelectionRect(
    x: cx0,
    y: cy0,
    width: w,
    height: h,
    isRange: isRange,
    clipped: clipped,
    rtl: rtl,
    composing: composing,
    queryGen: queryGen & 0xFFFFFFFF,
  );
}

/// Generation tracker and steady-state deduplicator for `TextInputTable.eventSelectionRect`.
final class NvControlledSelectionRect {
  int _lastQueryGen = 0;
  NvTextSelectionRect? _lastEmitted;

  bool hasPendingQuery(int queryGen) {
    final gen = queryGen & 0xFFFFFFFF;
    if (gen == 0) {
      _lastQueryGen = 0;
      return false;
    }
    return gen != _lastQueryGen;
  }

  void ackQuery(int queryGen) {
    final gen = queryGen & 0xFFFFFFFF;
    if (gen != 0) _lastQueryGen = gen;
  }

  bool shouldRunQuery(int queryGen) {
    if (!hasPendingQuery(queryGen)) return false;
    ackQuery(queryGen);
    return true;
  }

  bool shouldEmit(NvTextSelectionRect rect) {
    if ((rect.queryGen & 0xFFFFFFFF) != 0) return true;
    if (_lastEmitted == rect) return false;
    _lastEmitted = rect;
    return true;
  }

  void onUnsubscribed() {
    _lastEmitted = null;
  }
}
