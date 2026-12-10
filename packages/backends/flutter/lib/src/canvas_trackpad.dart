/// Flutter's trackpad pan/zoom stream as the raw `magnify` / `rotate` samples of the core trackpad
/// stage.
library;

import 'dart:math' as math;
import 'dart:ui' show Offset;

import 'package:nativeview_host/nativeview_host.dart';

import 'canvas_keys.dart';

/// Smallest multiplier a `magnify` sample carries (a pinch collapsing to zero stays valid).
const double nvTrackpadMinScale = 1e-4;

/// One trackpad pan/zoom stream (`PointerPanZoomStartEvent` .. `PointerPanZoomEndEvent`) as
/// per-sample raw `magnify` (scale multiplier) and `rotate` (clockwise radians) samples.
///
/// Flutter reports the scale and the rotation (clockwise radians) accumulated since the start of
/// the stream; the core expects per-sample deltas. Each kind begins on its first change (`began`
/// carries that change) and continues with `changed`, so a plain two-finger scroll emits nothing;
/// [end] closes every begun kind with an identity sample.
final class NvPanZoomPinch {
  double _scale = 1, _rotation = 0;
  bool _magnifying = false, _rotating = false;

  /// A kind began and has not ended.
  bool get active => _magnifying || _rotating;

  /// The samples of an update at cumulative [scale] / [rotation] (clockwise radians) with focal
  /// point ([x], [y]). A non-positive or non-finite scale and a non-finite rotation are skipped
  /// and keep their baseline.
  List<RuntimeEvent> update(double x, double y, double scale, double rotation,
      {int modifiers = 0, int timestampUs = 0}) {
    final out = <RuntimeEvent>[];
    if (scale.isFinite && scale > 0) {
      final ratio = math.max(scale / _scale, nvTrackpadMinScale);
      _scale = scale;
      if (_magnifying || ratio != 1) {
        final phase = _magnifying ? NvTrackpadPhase.changed : NvTrackpadPhase.began;
        if (RuntimeEvent.magnifyRaw(x, y, ratio, phase, modifiers: modifiers, timestampUs: timestampUs)
            case final e?) {
          out.add(e);
          _magnifying = true;
        }
      }
    }
    if (rotation.isFinite) {
      final delta = rotation - _rotation;
      _rotation = rotation;
      if (_rotating || delta != 0) {
        final phase = _rotating ? NvTrackpadPhase.changed : NvTrackpadPhase.began;
        if (RuntimeEvent.rotateRaw(x, y, delta, phase, modifiers: modifiers, timestampUs: timestampUs)
            case final e?) {
          out.add(e);
          _rotating = true;
        }
      }
    }
    return out;
  }

  /// Ends every begun kind at ([x], [y]) (`cancelled` when the stream was cut short) and resets
  /// the baselines for the next stream.
  List<RuntimeEvent> end(double x, double y, {bool cancelled = false, int modifiers = 0, int timestampUs = 0}) {
    final phase = cancelled ? NvTrackpadPhase.cancelled : NvTrackpadPhase.ended;
    final out = <RuntimeEvent>[
      if (_magnifying)
        if (RuntimeEvent.magnifyRaw(x, y, 1, phase, modifiers: modifiers, timestampUs: timestampUs) case final e?) e,
      if (_rotating)
        if (RuntimeEvent.rotateRaw(x, y, 0, phase, modifiers: modifiers, timestampUs: timestampUs) case final e?) e,
    ];
    _scale = 1;
    _rotation = 0;
    _magnifying = _rotating = false;
    return out;
  }
}

/// The trackpad pan/zoom streams of one canvas by Flutter pointer, dispatched through `dispatch`
/// (`NvCanvasController.dispatchPointer`) with the held modifier keys.
final class NvPanZoomPinches {
  final Map<int, NvPanZoomPinch> _streams = <int, NvPanZoomPinch>{};

  /// `PointerPanZoomStartEvent`.
  void start(int pointer) => _streams[pointer] = NvPanZoomPinch();

  /// `PointerPanZoomUpdateEvent` at local [p] with cumulative [scale] / [rotation].
  void update(int pointer, Offset p, double scale, double rotation, int timestampUs, void Function(RuntimeEvent) dispatch) =>
      _streams[pointer]
          ?.update(p.dx, p.dy, scale, rotation, modifiers: nvHardwareModifiers(), timestampUs: timestampUs)
          .forEach(dispatch);

  /// `PointerPanZoomEndEvent` at local [p].
  void end(int pointer, Offset p, int timestampUs, void Function(RuntimeEvent) dispatch) =>
      _streams.remove(pointer)?.end(p.dx, p.dy, modifiers: nvHardwareModifiers(), timestampUs: timestampUs).forEach(dispatch);

  /// Cancels every stream (the canvas detached); `dispatch` is `null` once the controller is gone.
  void cancelAll(void Function(RuntimeEvent)? dispatch) {
    if (dispatch != null) {
      for (final s in _streams.values) {
        s.end(0, 0, cancelled: true).forEach(dispatch);
      }
    }
    _streams.clear();
  }
}
