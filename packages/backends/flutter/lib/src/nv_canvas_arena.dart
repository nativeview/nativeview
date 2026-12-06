part of 'nv_canvas_view.dart';

/// The canvas's member of Flutter's gesture arena: every contact on the canvas is forwarded to
/// the core pointer stage as raw samples (hit testing, capture, `:hover` / `:active`, `Press`,
/// slop, touch scroll drags, long press: all decided by the core gesture arena). It accepts
/// eagerly once the core keeps the stream (an NV node claimed it, or a core gesture took it
/// over), so an enclosing Flutter scrollable never steals an NV slider or NV scroll; losing to
/// one sends the core a `pointerCancel`.
final class _NvArenaMember extends OneSequenceGestureRecognizer {
  _NvArenaMember(this._canvas);

  final RenderNvCanvas _canvas;

  /// Button code (`0` primary, `1` middle, `2` secondary) and device of each tracked contact's
  /// down: an up reports no button, and the core needs it to tell a secondary release from a
  /// primary one.
  final Map<int, (int, PointerDeviceKind)> _tracked = <int, (int, PointerDeviceKind)>{};
  final Set<int> _accepted = <int>{};

  @override
  void addAllowedPointer(PointerDownEvent event) {
    startTrackingPointer(event.pointer, event.transform);
    final button = RenderNvCanvas._button(event.buttons);
    _tracked[event.pointer] = (button, event.kind);
    final outcome = _canvas._forward(event, NvInteractionEvent.pointerDown, button);
    _keep(event.pointer, outcome);
    final primary = button == 0 && (event.kind == PointerDeviceKind.mouse || _tracked.length == 1);
    if (primary && outcome & nvPointerOutcomeModalBarrier == 0) {
      _canvas._focusOnPress(event.localPosition);
    }
  }

  @override
  void handleEvent(PointerEvent event) {
    final button = _tracked[event.pointer]?.$1 ?? 0;
    switch (event) {
      case PointerMoveEvent():
        _keep(event.pointer, _canvas._forward(event, NvInteractionEvent.pointerMove, button));
      case PointerUpEvent():
        _canvas._forward(event, NvInteractionEvent.pointerUp, button);
        _end(event.pointer);
      case PointerCancelEvent():
        _canvas._forward(event, NvInteractionEvent.pointerCancel, button);
        _end(event.pointer);
      default:
    }
  }

  void _keep(int pointer, int outcome) {
    if (outcome & (nvPointerOutcomeClaimed | nvPointerOutcomeConsumed) != 0 && _accepted.add(pointer)) {
      resolvePointer(pointer, GestureDisposition.accepted);
    }
  }

  void _end(int pointer) {
    _tracked.remove(pointer);
    _accepted.remove(pointer);
    stopTrackingPointer(pointer);
  }

  @override
  void rejectGesture(int pointer) {
    // An enclosing Flutter recognizer won: the core cancels the contact (W3C `pointercancel`).
    if (_tracked[pointer] case (_, final kind)) {
      _canvas._cancel(pointer, kind);
      _end(pointer);
    }
  }

  /// Cancels every tracked contact in the core (controller swap, detach).
  void cancelAll() {
    for (final pointer in _tracked.keys.toList()) {
      rejectGesture(pointer);
    }
  }

  @override
  void didStopTrackingLastPointer(int pointer) {}

  @override
  String get debugDescription => 'nv canvas';
}
