import 'generated/scene_facts.generated.dart';

/// Whether a host consumes the press of a close-request key ([isCloseRequestKey],
/// [INV:close-request-single-path]). The answer is decided once, on the press's first DOWN, from
/// the `close_target` scene fact, and kept for its repeats and its UP: the overlay is closed by
/// the time the UP arrives, so the UP of a consumed press is still consumed and a lone UP (its DOWN
/// went elsewhere) never is. The host forwards every DOWN and UP as a plain key itself.
final class CloseKeyPress {
  /// The close key whose in-flight press is consumed, else `null`.
  String? _consumed;

  /// A DOWN of [key]; [closeTarget] is the last frame's fact. Returns whether it is consumed.
  bool down(String key, {required bool repeat, required int closeTarget}) {
    if (!repeat) {
      _consumed = closeTarget != 0 && isCloseRequestKey(key) ? key : null;
    }
    return key == _consumed;
  }

  /// The UP of [key]: consumed iff its DOWN was.
  bool up(String key) {
    if (key != _consumed) {
      return false;
    }
    _consumed = null;
    return true;
  }
}
