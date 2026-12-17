part of 'canvas_controller.dart';

/// Table keys an [NvCanvasController] last reported to its runtime.
final Expando<List<Key64>> _reportedHostTables = Expando<List<Key64>>('nvReportedHostTables');

/// Host environment report of [NvCanvasController] (`NV_EVENT_WINDOW_HOST_ENVIRONMENT`).
extension NvCanvasHostEnvironment on NvCanvasController {
  /// Table keys last reported by [reportHostLeaves], in registration order without duplicates.
  List<Key64> get reportedHostTables => _reportedHostTables[this] ?? const <Key64>[];

  /// Tells the runtime this host renders with Flutter (`nvHostToolkitFlutter`) and realizes the
  /// table of every leaf in [leaves]; controls with a native leaf choose it only for those tables.
  /// The runtime replays the latest report to every app it attaches. An unchanged set is not
  /// re-sent. The controller reports at session start; [NvCanvasView] reports its painters, layer
  /// painters and overlays whenever they change.
  void reportHostLeaves(Iterable<NvTableLeaf> leaves) {
    if (isDisposed) return;
    final keys = <Key64>{for (final leaf in leaves) leaf.tableKey}.toList(growable: false);
    final previous = _reportedHostTables[this];
    if (previous != null && listEquals(previous, keys)) return;
    try {
      session.pushHostEnvironment(nvHostToolkitFlutter, keys);
      _reportedHostTables[this] = keys;
    } on RuntimeException catch (e, st) {
      _report(e, st);
    }
  }
}
