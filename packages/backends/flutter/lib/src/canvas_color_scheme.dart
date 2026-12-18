part of 'canvas_controller.dart';

/// The app's colour scheme of one real [NvCanvasController] (absent on `implements` test doubles,
/// which read a constant `NONE`).
final Expando<ValueNotifier<int>> _colorScheme = Expando<ValueNotifier<int>>('nvColorScheme');

/// The runtime's `color_scheme` scene fact (`nvColorScheme*`): the light or dark appearance the app
/// declares for its window, which [NvCanvasView] applies to the system status and navigation bars.
extension NvCanvasColorScheme on NvCanvasController {
  /// The latest published frame's `color_scheme` fact (`nvColorSchemeNone` when none declared).
  ValueListenable<int> get colorScheme => _colorScheme[this] ??= ValueNotifier<int>(nvColorSchemeNone);

  void _syncColorScheme() {
    final scheme = withTree((t) => t.s.facts.colorScheme);
    (_colorScheme[this] ??= ValueNotifier<int>(scheme)).value = scheme;
  }
}
