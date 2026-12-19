/// Encoding of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push every host sends on `NV_SERVICE_WINDOW`:
/// which toolkit it renders with (`nvHostToolkit*`) and which node tables it realizes (the
/// `tableKey` of every registered module leaf). Controls with a native leaf choose it only when the
/// host declares that leaf's table; the runtime replays the latest report to every app it
/// attaches, so hosts send it after registering their leaves and again whenever the set changes.
/// Byte-identical to Rust `nativeview_abi::encode_host_environment` and the C++
/// `nv::host::encode_host_environment`.
library;

import 'dart:typed_data';

import '../codec/key64.dart';
import '../generated/nv_abi_const.generated.dart';

/// The little-endian `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload for [toolkit] (`nvHostToolkit*`)
/// and [tableKeys], in order; keys past `nvHostEnvironmentMaxTables` are dropped.
Uint8List encodeHostEnvironment(int toolkit, List<Key64> tableKeys) {
  final count = tableKeys.length < nvHostEnvironmentMaxTables ? tableKeys.length : nvHostEnvironmentMaxTables;
  final out = Uint8List(nvHostEnvironmentHeaderBytes + count * 8);
  write32LE(out, 0, toolkit);
  write32LE(out, 4, count);
  for (var i = 0; i < count; i++) {
    tableKeys[i].writeLE(out, nvHostEnvironmentHeaderBytes + i * 8);
  }
  return out;
}

/// One hardware display cutout bounding rectangle in logical points.
final class NvDisplayCutoutRectData {
  const NvDisplayCutoutRectData({
    required this.x, required this.y, required this.width, required this.height,
    required this.cornerRadius, required this.kind, required this.edge,
  });
  final double x, y, width, height, cornerRadius;
  final NvDisplayCutoutKind kind;
  final NvDisplayCutoutEdge edge;
}

double _nonNeg(double v) => v.isFinite && v > 0 ? v : 0.0;

/// Encodes `(top, right, bottom, left)` into the 16-byte `NV_EVENT_WINDOW_SAFE_AREA_INSETS` payload.
Uint8List encodeSafeAreaInsets(double top, double right, double bottom, double left) {
  final out = Uint8List(nvWindowSafeAreaInsetsBytes);
  final bd = ByteData.sublistView(out);
  bd.setFloat32(0, _nonNeg(top), Endian.little);
  bd.setFloat32(4, _nonNeg(right), Endian.little);
  bd.setFloat32(8, _nonNeg(bottom), Endian.little);
  bd.setFloat32(12, _nonNeg(left), Endian.little);
  return out;
}

/// Classifies one cutout bounding rect in logical points into `(kind, edge, cornerRadius)`.
(NvDisplayCutoutKind, NvDisplayCutoutEdge, double) classifyDisplayCutoutRect(
  double x, double y, double width, double height, double viewportW, double viewportH,
) {
  final w = _nonNeg(width), h = _nonNeg(height);
  if (w <= 0 || h <= 0) return (NvDisplayCutoutKind.none, NvDisplayCutoutEdge.none, 0);
  final sx = _nonNeg(x), sy = _nonNeg(y);
  final dTop = sy, dLeft = sx;
  final dRight = (viewportW - (sx + w)) > 0 ? (viewportW - (sx + w)) : 0.0;
  final dBottom = (viewportH - (sy + h)) > 0 ? (viewportH - (sy + h)) : 0.0;
  final NvDisplayCutoutEdge edge;
  final double major, minor, gap;
  if (dTop <= dLeft && dTop <= dRight && dTop <= dBottom) {
    edge = NvDisplayCutoutEdge.top; major = w; minor = h; gap = dTop;
  } else if (dLeft <= dRight && dLeft <= dBottom) {
    edge = NvDisplayCutoutEdge.left; major = h; minor = w; gap = dLeft;
  } else if (dRight <= dBottom) {
    edge = NvDisplayCutoutEdge.right; major = h; minor = w; gap = dRight;
  } else {
    edge = NvDisplayCutoutEdge.bottom; major = w; minor = h; gap = dBottom;
  }
  final aspect = minor > 0 ? major / minor : 1.0;
  if (major <= 56 && minor <= 56 && aspect <= 1.65) {
    return (NvDisplayCutoutKind.punchHole, edge, minor * 0.5);
  }
  if (gap >= 4 && aspect >= 1.65 && major <= 180) {
    return (NvDisplayCutoutKind.dynamicIsland, edge, minor * 0.5);
  }
  return (NvDisplayCutoutKind.notch, edge, minor * 0.4 < 16 ? minor * 0.4 : 16);
}

/// Encodes a canonical little-endian `NV_EVENT_WINDOW_DISPLAY_CUTOUT` payload (`20 + n * 24` bytes).
Uint8List encodeDisplayCutout({
  double safeTop = 0, double safeRight = 0, double safeBottom = 0, double safeLeft = 0,
  NvDisplayCutoutKind kind = NvDisplayCutoutKind.none,
  int flags = 0,
  List<NvDisplayCutoutRectData> rects = const <NvDisplayCutoutRectData>[],
}) {
  final valid = <NvDisplayCutoutRectData>[
    for (final r in rects)
      if (_nonNeg(r.width) > 0 && _nonNeg(r.height) > 0) r,
  ];
  final count = valid.length < nvDisplayCutoutMaxRects ? valid.length : nvDisplayCutoutMaxRects;
  final effKind = (kind == NvDisplayCutoutKind.none && count > 0) ? valid[0].kind : kind;
  final out = Uint8List(nvDisplayCutoutHeaderBytes + count * nvDisplayCutoutRectBytes);
  final bd = ByteData.sublistView(out);
  bd.setFloat32(0, _nonNeg(safeTop), Endian.little);
  bd.setFloat32(4, _nonNeg(safeRight), Endian.little);
  bd.setFloat32(8, _nonNeg(safeBottom), Endian.little);
  bd.setFloat32(12, _nonNeg(safeLeft), Endian.little);
  out[16] = effKind.code;
  out[17] = count;
  bd.setUint16(18, flags, Endian.little);
  for (var i = 0; i < count; i++) {
    final r = valid[i];
    final off = nvDisplayCutoutHeaderBytes + i * nvDisplayCutoutRectBytes;
    bd.setFloat32(off, _nonNeg(r.x), Endian.little);
    bd.setFloat32(off + 4, _nonNeg(r.y), Endian.little);
    bd.setFloat32(off + 8, _nonNeg(r.width), Endian.little);
    bd.setFloat32(off + 12, _nonNeg(r.height), Endian.little);
    bd.setFloat32(off + 16, _nonNeg(r.cornerRadius), Endian.little);
    out[off + 20] = r.kind.code;
    out[off + 21] = r.edge.code;
  }
  return out;
}
