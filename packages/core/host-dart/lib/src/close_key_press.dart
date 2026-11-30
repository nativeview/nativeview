import 'generated/scene_facts.generated.dart';

/// The verdict of [CloseKeyPress.up]: [forward] the UP to the runtime (its DOWN was recorded, or
/// it is no close key); the host [consumed] it (its press was consumed).
typedef CloseKeyUp = ({bool forward, bool consumed});

/// The in-flight presses of the close-request keys ([isCloseRequestKey],
/// [INV:close-request-single-path]): whether a host consumes each press and whether its UP is
/// forwarded at all. Every first DOWN of a close key starts a press; whether it is consumed is
/// decided there, from the `close_target` scene fact, and kept for its repeats and its UP (the
/// overlay is closed by the time the UP arrives). An UP without a recorded DOWN (its DOWN went
/// elsewhere, or the platform already synthesized the whole press) is dropped: never forwarded,
/// never consumed. Other keys pass through untracked. The host forwards every DOWN, and every UP
/// [up] answers `forward` for.
final class CloseKeyPress {
  /// Bit `i`: the press of `closeRequestKeys[i]` is in flight / consumed.
  int _inFlight = 0;
  int _consumed = 0;

  static int _bit(String key) {
    final i = closeRequestKeys.indexOf(key);
    return i < 0 ? 0 : 1 << i;
  }

  /// A DOWN of [key]; [closeTarget] is the last frame's fact. Returns whether it is consumed.
  bool down(String key, {required bool repeat, required int closeTarget}) {
    final b = _bit(key);
    if (b != 0 && !repeat) {
      _inFlight |= b;
      _consumed = closeTarget != 0 ? _consumed | b : _consumed & ~b;
    }
    return _inFlight & _consumed & b != 0;
  }

  /// The UP of [key]: forwarded iff its DOWN was recorded (or it is no close key), consumed iff its
  /// press was.
  CloseKeyUp up(String key) {
    final b = _bit(key);
    if (b == 0) {
      return (forward: true, consumed: false);
    }
    if (_inFlight & b == 0) {
      return (forward: false, consumed: false);
    }
    final verdict = (forward: true, consumed: _consumed & b != 0);
    _inFlight &= ~b;
    _consumed &= ~b;
    return verdict;
  }
}
