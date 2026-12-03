/// Pure-Dart constants and validation result types for flat `nve.res.draw_list` streams.
library;

import 'dart:typed_data';

import 'package:nve_host/nve_draw_list.generated.dart';
import 'package:nve_host/nve_host.dart' show Key64;

import 'nve_canvas_tables.generated.dart';

/// Resource kind of `nve.canvas` draw lists (`nve.res.draw_list`), single-sourced from [CanvasTable].
const Key64 drawListResourceKind = CanvasTable.drawListResourceKind;

/// Fixed byte length of the flat `nve.res.draw_list` header (word 0: little-endian `u32 opCount`).
const int nveDrawHeaderSize = NveDrawList.headerSize;

/// Strict upper bound on operations per draw list (`MAX_DRAW_OPS`).
const int nveDrawMaxOps = NveDrawList.maxDrawOps;

/// Strict upper bound on vertices inside a single `StrokePolyline` (`MAX_POLYLINE_POINTS`).
const int nveDrawMaxPolylinePoints = NveDrawList.maxPolylinePoints;

/// Maximum nested `ClipRect` stack depth guarded during painting.
const int nveDrawMaxClipDepth = NveDrawList.maxClipDepth;

/// Little-endian `u32` opcodes encoded inside a flat `nve.res.draw_list` word stream
/// matching `packages/modules/canvas/src/flat.rs`.
abstract final class NveDrawOpcode {
  static const int clear = NveDrawList.opClear;
  static const int fillRect = NveDrawList.opFillRect;
  static const int fillRoundedRect = NveDrawList.opFillRoundedRect;
  static const int fillCircle = NveDrawList.opFillCircle;
  static const int strokeLine = NveDrawList.opStrokeLine;
  static const int strokePolyline = NveDrawList.opStrokePolyline;
  static const int clipRect = NveDrawList.opClipRect;
  static const int restoreClip = NveDrawList.opRestoreClip;
}

/// Error categories returned when validating or painting a flat `nve.res.draw_list` buffer.
enum NveDrawListErrorCode {
  truncated,
  opCountExceedsLimit,
  polylinePointCountExceedsLimit,
  unknownOpcode,
  nonFiniteFloat,
  negativeFloat,
  trailingBytes,
}

/// Structured, non-throwing validation or paint result for a flat `nve.res.draw_list` buffer.
class NveDrawListResult {
  const NveDrawListResult.ok({
    required this.opCount,
  })  : errorCode = null,
        errorMessage = null;

  const NveDrawListResult.err(this.errorCode, this.errorMessage) : opCount = 0;

  final int opCount;
  final NveDrawListErrorCode? errorCode;
  final String? errorMessage;

  bool get isOk => errorCode == null;

  @override
  String toString() => isOk
      ? 'NveDrawListResult.ok(ops=$opCount)'
      : 'NveDrawListResult.err($errorCode: $errorMessage)';
}

/// Maps a generated [NveDrawListError] into a structured [NveDrawListResult].
NveDrawListResult mapNveDrawListError(NveDrawListError err) {
  switch (err) {
    case NveDrawListError.truncated:
      return const NveDrawListResult.err(
        NveDrawListErrorCode.truncated,
        'Truncated flat draw-list payload',
      );
    case NveDrawListError.opCountExceedsLimit:
      return const NveDrawListResult.err(
        NveDrawListErrorCode.opCountExceedsLimit,
        'Draw-list op count exceeds limit $nveDrawMaxOps',
      );
    case NveDrawListError.sliceLenExceedsLimit:
      return const NveDrawListResult.err(
        NveDrawListErrorCode.polylinePointCountExceedsLimit,
        'StrokePolyline point count exceeds limit $nveDrawMaxPolylinePoints',
      );
    case NveDrawListError.unknownOpcode:
      return const NveDrawListResult.err(
        NveDrawListErrorCode.unknownOpcode,
        'Unknown draw-list opcode',
      );
    case NveDrawListError.nonFiniteFloat:
      return const NveDrawListResult.err(
        NveDrawListErrorCode.nonFiniteFloat,
        'Non-finite float in draw-list stream',
      );
    case NveDrawListError.negativeFloat:
    case NveDrawListError.nonPositiveFloat: // no draw-list field is `FloatConstraint::Positive`
      return const NveDrawListResult.err(
        NveDrawListErrorCode.negativeFloat,
        'Negative radius or stroke width in draw-list stream',
      );
    case NveDrawListError.trailingBytes:
      return const NveDrawListResult.err(
        NveDrawListErrorCode.trailingBytes,
        'Unexpected trailing bytes after draw-list op stream',
      );
  }
}

/// Strictly validates a flat `nve.res.draw_list` (`u32`-word) buffer zero-copy.
NveDrawListResult validateNveDrawList(Uint8List bytes) {
  if (bytes.lengthInBytes < nveDrawHeaderSize) {
    return mapNveDrawListError(NveDrawListError.truncated);
  }
  final ByteData view = ByteData.sublistView(bytes);
  final NveDrawListError? err = NveDrawList.validateView(view);
  if (err != null) {
    return mapNveDrawListError(err);
  }
  return NveDrawListResult.ok(opCount: view.getUint32(0, Endian.little));
}
