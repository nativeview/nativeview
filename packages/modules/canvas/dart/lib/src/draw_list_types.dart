/// Pure-Dart constants and validation result types for flat `nv.res.draw_list` streams.
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show Key64;

import 'nv_canvas_tables.generated.dart';
import 'nv_draw_list.generated.dart';

/// Resource kind of `nv.canvas` draw lists (`nv.res.draw_list`), single-sourced from [CanvasTable].
const Key64 drawListResourceKind = CanvasTable.drawListResourceKind;

/// Fixed byte length of the flat `nv.res.draw_list` header (word 0: little-endian `u32 opCount`).
const int nvDrawHeaderSize = NvDrawList.headerSize;

/// Strict upper bound on operations per draw list (`MAX_DRAW_OPS`).
const int nvDrawMaxOps = NvDrawList.maxDrawOps;

/// Strict upper bound on vertices inside a single `StrokePolyline` (`MAX_POLYLINE_POINTS`).
const int nvDrawMaxPolylinePoints = NvDrawList.maxPolylinePoints;

/// Maximum nested `ClipRect` stack depth guarded during painting.
const int nvDrawMaxClipDepth = NvDrawList.maxClipDepth;

/// Little-endian `u32` opcodes encoded inside a flat `nv.res.draw_list` word stream
/// matching `packages/modules/canvas/src/flat.rs`.
abstract final class NvDrawOpcode {
  static const int clear = NvDrawList.opClear;
  static const int fillRect = NvDrawList.opFillRect;
  static const int fillRoundedRect = NvDrawList.opFillRoundedRect;
  static const int fillCircle = NvDrawList.opFillCircle;
  static const int strokeLine = NvDrawList.opStrokeLine;
  static const int strokePolyline = NvDrawList.opStrokePolyline;
  static const int clipRect = NvDrawList.opClipRect;
  static const int restoreClip = NvDrawList.opRestoreClip;
}

/// Error categories returned when validating or painting a flat `nv.res.draw_list` buffer.
enum NvDrawListErrorCode {
  truncated,
  opCountExceedsLimit,
  polylinePointCountExceedsLimit,
  unknownOpcode,
  nonFiniteFloat,
  negativeFloat,
  trailingBytes,
}

/// Structured, non-throwing validation or paint result for a flat `nv.res.draw_list` buffer.
class NvDrawListResult {
  const NvDrawListResult.ok({
    required this.opCount,
  })  : errorCode = null,
        errorMessage = null;

  const NvDrawListResult.err(this.errorCode, this.errorMessage) : opCount = 0;

  final int opCount;
  final NvDrawListErrorCode? errorCode;
  final String? errorMessage;

  bool get isOk => errorCode == null;

  @override
  String toString() => isOk
      ? 'NvDrawListResult.ok(ops=$opCount)'
      : 'NvDrawListResult.err($errorCode: $errorMessage)';
}

/// Maps a generated [NvDrawListError] into a structured [NvDrawListResult].
NvDrawListResult mapNvDrawListError(NvDrawListError err) {
  switch (err) {
    case NvDrawListError.truncated:
      return const NvDrawListResult.err(
        NvDrawListErrorCode.truncated,
        'Truncated flat draw-list payload',
      );
    case NvDrawListError.opCountExceedsLimit:
      return const NvDrawListResult.err(
        NvDrawListErrorCode.opCountExceedsLimit,
        'Draw-list op count exceeds limit $nvDrawMaxOps',
      );
    case NvDrawListError.sliceLenExceedsLimit:
      return const NvDrawListResult.err(
        NvDrawListErrorCode.polylinePointCountExceedsLimit,
        'StrokePolyline point count exceeds limit $nvDrawMaxPolylinePoints',
      );
    case NvDrawListError.unknownOpcode:
      return const NvDrawListResult.err(
        NvDrawListErrorCode.unknownOpcode,
        'Unknown draw-list opcode',
      );
    case NvDrawListError.nonFiniteFloat:
      return const NvDrawListResult.err(
        NvDrawListErrorCode.nonFiniteFloat,
        'Non-finite float in draw-list stream',
      );
    case NvDrawListError.negativeFloat:
    case NvDrawListError.nonPositiveFloat: // no draw-list field is `FloatConstraint::Positive`
      return const NvDrawListResult.err(
        NvDrawListErrorCode.negativeFloat,
        'Negative radius or stroke width in draw-list stream',
      );
    case NvDrawListError.trailingBytes:
      return const NvDrawListResult.err(
        NvDrawListErrorCode.trailingBytes,
        'Unexpected trailing bytes after draw-list op stream',
      );
  }
}

/// Strictly validates a flat `nv.res.draw_list` (`u32`-word) buffer zero-copy.
NvDrawListResult validateNvDrawList(Uint8List bytes) {
  if (bytes.lengthInBytes < nvDrawHeaderSize) {
    return mapNvDrawListError(NvDrawListError.truncated);
  }
  final ByteData view = ByteData.sublistView(bytes);
  final NvDrawListError? err = NvDrawList.validateView(view);
  if (err != null) {
    return mapNvDrawListError(err);
  }
  return NvDrawListResult.ok(opCount: view.getUint32(0, Endian.little));
}
