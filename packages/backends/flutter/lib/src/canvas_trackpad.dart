/// Flutter's trackpad pan/zoom stream as the raw `magnify` / `rotate` samples of the core trackpad
/// stage.
library;

import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'canvas_controller.dart';
import 'canvas_keys.dart';
import 'scroll_paging.dart';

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
  double _scale = 1, _rotation = 0, _lastX = 0, _lastY = 0;
  bool _magnifying = false, _rotating = false;

  /// A kind began and has not ended.
  bool get active => _magnifying || _rotating;

  /// The samples of an update at cumulative [scale] / [rotation] (clockwise radians) with focal
  /// point ([x], [y]). A sample `RuntimeEvent` refuses (a non-finite focal point or delta, a
  /// non-positive scale, a value past `f32` range) changes no state: the baselines stay.
  List<RuntimeEvent> update(double x, double y, double scale, double rotation,
      {int modifiers = 0, int timestampUs = 0}) {
    final out = <RuntimeEvent>[];
    if (scale.isFinite && scale > 0) {
      final ratio = math.max(scale / _scale, nvTrackpadMinScale);
      if (_magnifying || ratio != 1) {
        final phase = _magnifying ? NvTrackpadPhase.changed : NvTrackpadPhase.began;
        if (RuntimeEvent.magnifyRaw(x, y, ratio, phase, modifiers: modifiers, timestampUs: timestampUs)
            case final e?) {
          out.add(e);
          _magnifying = true;
          _scale = scale;
        }
      }
    }
    if (rotation.isFinite) {
      final delta = rotation - _rotation;
      if (_rotating || delta != 0) {
        final phase = _rotating ? NvTrackpadPhase.changed : NvTrackpadPhase.began;
        if (RuntimeEvent.rotateRaw(x, y, delta, phase, modifiers: modifiers, timestampUs: timestampUs)
            case final e?) {
          out.add(e);
          _rotating = true;
          _rotation = rotation;
        }
      }
    }
    if (out.isNotEmpty) {
      _lastX = x;
      _lastY = y;
    }
    return out;
  }

  /// Ends every begun kind at ([x], [y]), the last focal point when that is not finite
  /// (`cancelled` when the stream was cut short), and resets the baselines for the next stream.
  List<RuntimeEvent> end(double x, double y, {bool cancelled = false, int modifiers = 0, int timestampUs = 0}) {
    final phase = cancelled ? NvTrackpadPhase.cancelled : NvTrackpadPhase.ended;
    final (ex, ey) = x.isFinite && y.isFinite ? (x, y) : (_lastX, _lastY);
    final out = <RuntimeEvent>[
      if (_magnifying)
        if (RuntimeEvent.magnifyRaw(ex, ey, 1, phase, modifiers: modifiers, timestampUs: timestampUs) case final e?) e,
      if (_rotating)
        if (RuntimeEvent.rotateRaw(ex, ey, 0, phase, modifiers: modifiers, timestampUs: timestampUs) case final e?) e,
    ];
    _scale = 1;
    _rotation = 0;
    _magnifying = _rotating = false;
    return out;
  }

  /// [end] at the last focal point as `cancelled` (a detach, a controller swap, a restarted pointer).
  List<RuntimeEvent> cancel() => end(double.nan, double.nan, cancelled: true);
}

/// The trackpad pan/zoom streams of one canvas by Flutter pointer: the pan scrolls the scroll
/// container under the start point through core `apply_scroll_chain`; the pinch and rotation become
/// raw `magnify` / `rotate` samples at the focal point, with the held modifier keys.
final class NvPanZoomStreams {
  final Map<int, (int?, NvPanZoomPinch)> _streams = <int, (int?, NvPanZoomPinch)>{};

  /// Routes a `PointerPanZoom{Start,Update,End}Event` to [c]; `false` for any other event.
  bool handle(PointerEvent event, NvCanvasController c) {
    final p = event.localPosition, ts = event.timeStamp.inMicroseconds;
    switch (event) {
      case PointerPanZoomStartEvent(:final pointer):
        // A stream still open on this pointer (its end never arrived) is cancelled first.
        _streams.remove(pointer)?.$2.cancel().forEach(c.dispatchPointer);
        _streams[pointer] = (c.scrollableAt(p), NvPanZoomPinch());
      case PointerPanZoomUpdateEvent(:final pointer, :final localPanDelta, :final scale, :final rotation):
        final Object? stream = _streams[pointer];
        if (stream case (final int? scroller, final NvPanZoomPinch pinch)) {
          if (scroller != null) c.dispatchWheel(scroller, -localPanDelta, timestampUs: ts);
          pinch.update(p.dx, p.dy, scale, rotation, modifiers: nvHardwareModifiers(), timestampUs: ts).forEach(c.dispatchPointer);
        }
      case PointerPanZoomEndEvent(:final pointer):
        if (_streams.remove(pointer) case (final scroller, final pinch)?) {
          if (scroller != null) NvScrollPagingCoordinator.of(c)?.endPanZoom();
          pinch.end(p.dx, p.dy, modifiers: nvHardwareModifiers(), timestampUs: ts).forEach(c.dispatchPointer);
        }
      default:
        return false;
    }
    return true;
  }

  /// Cancels every stream at its last focal point (the canvas detached or changed controller);
  /// `dispatch` is `null` once the controller is gone.
  void cancelAll(void Function(RuntimeEvent)? dispatch) {
    final pinches = [for (final s in _streams.values) s.$2];
    _streams.clear();
    if (dispatch != null) {
      for (final pinch in pinches) {
        pinch.cancel().forEach(dispatch);
      }
    }
  }
}
