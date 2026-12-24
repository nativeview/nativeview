import '../generated/scene_facts.generated.dart';

/// [CloseKeyPress.up] bit: forward the UP to the runtime (its DOWN was recorded, or it is no
/// close key).
const int closeKeyUpForward = 1;

/// [CloseKeyPress.up] bit: the host consumes the UP (its press was consumed).
const int closeKeyUpConsumed = 2;

/// The in-flight presses of the close-request keys ([isCloseRequestKey],
/// [INV:close-request-single-path]): whether a host consumes each press and whether its UP is
/// forwarded at all. Every first DOWN of a close key starts a press, and so does a repeat with no
/// press in flight (its first DOWN went elsewhere: the repeat is the press's first DOWN here, its
/// UP is paired with it); whether it is consumed is
/// decided there, from the `close_target` scene fact, and kept for its repeats and its UP (the
/// overlay is closed by the time the UP arrives). An UP without a recorded DOWN (its DOWN went
/// elsewhere, or the platform already synthesized the whole press) is dropped: never forwarded,
/// never consumed. Other keys pass through untracked. The host forwards every DOWN, and every UP
/// [up] answers [closeKeyUpForward] for. Allocation-free.
final class CloseKeyPress {
  /// Bit `i`: the press of `closeRequestKeys[i]` is in flight / consumed.
  int _inFlight = 0;
  int _consumed = 0;

  static int _bit(String key) {
    final i = closeRequestKeys.indexOf(key);
    return i < 0 ? 0 : 1 << i;
  }

  /// A DOWN of [key]; [closeTarget] is the last frame's fact, [appConsumed] what the runtime said
  /// about the key. Returns whether it is consumed.
  bool down(String key, {required bool repeat, required int closeTarget, bool appConsumed = false}) {
    final b = _bit(key);
    if (b != 0 && (!repeat || _inFlight & b == 0)) {
      _inFlight |= b;
      _consumed = closeTarget != 0 || appConsumed ? _consumed | b : _consumed & ~b;
    }
    return _inFlight & _consumed & b != 0;
  }

  /// The UP of [key]: [closeKeyUpForward] iff its DOWN was recorded (or it is no close key), plus
  /// [closeKeyUpConsumed] iff its press was consumed.
  int up(String key) {
    final b = _bit(key);
    if (b == 0 || _inFlight & b == 0) {
      return b == 0 ? closeKeyUpForward : 0;
    }
    final verdict = closeKeyUpForward | (_consumed & b != 0 ? closeKeyUpConsumed : 0);
    _inFlight &= ~b;
    _consumed &= ~b;
    return verdict;
  }
}
