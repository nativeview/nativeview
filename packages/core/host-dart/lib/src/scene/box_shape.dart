/// Pure-Dart (web-safe) interface and verb constants for the single-source `nv_box_shape_*`
/// geometry kernel (`nv.res.box_shape`).
library;

import 'dart:typed_data' show Uint8List;

import '../codec/key64.dart' show read32LE;

/// `NV_PATH_VERB_MOVE_TO`: 2 floats `(x, y)`.
const int nvPathVerbMoveTo = 0;

/// `NV_PATH_VERB_LINE_TO`: 2 floats `(x, y)`.
const int nvPathVerbLineTo = 1;

/// `NV_PATH_VERB_CUBIC_TO`: 6 floats `(c1x, c1y, c2x, c2y, x, y)`.
const int nvPathVerbCubicTo = 2;

/// `NV_PATH_VERB_CLOSE`: 0 floats.
const int nvPathVerbClose = 3;

/// Returns `true` when [bytes] is a non-empty, 4-byte-aligned `nv.res.box_shape` payload whose
/// leading tag is not `BoxShape::None` (`0`).
bool nvBoxShapeBytesActive(Uint8List bytes) =>
    bytes.length >= 4 && (bytes.length & 3) == 0 && read32LE(bytes, 0) != 0;

/// Single-source resolver for flat `nv.res.box_shape` bytes.
///
/// Implemented on native targets by `BoxShapeFfiResolver` (calling `nv_box_shape_resolve` and
/// `nv_box_shape_contains_point` in `libnv_runtime` via `dart:ffi`).
abstract interface class NvBoxShapeResolver {
  /// Resolves [shapeBytes] anchored at `(x, y, width, height)` with concentric [insetPx]
  /// (`> 0` shrinks inward, `< 0` expands outward) and streams cubic Bézier verbs into the
  /// callbacks. Returns `true` when valid and at least one verb was emitted.
  bool resolve(
    Uint8List shapeBytes,
    double x,
    double y,
    double width,
    double height,
    double insetPx, {
    required void Function(double x, double y) moveTo,
    required void Function(double x, double y) lineTo,
    required void Function(double c1x, double c1y, double c2x, double c2y, double x, double y) cubicTo,
    required void Function() close,
  });

  /// Evaluates whether local point `(px, py)` inside `(0..width, 0..height)` lies within [shapeBytes].
  bool containsPoint(Uint8List shapeBytes, double px, double py, double width, double height);
}
