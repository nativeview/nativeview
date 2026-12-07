/// Overlay focus restore & modal trap coordinator for [NvCanvasController].
library;

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_tree.dart';

/// Tracks open overlays / openers across frames, traps focus into topmost modals, and coalesces
/// re-entrant overlay updates without dropping transitions or leaking across scene epochs.
final class NvOverlayFocusCoordinator {
  final OverlayFocusRestore _restore = OverlayFocusRestore();
  int _focusModal = 0;
  int _lastSceneEpoch = 0;
  bool _settling = false;
  bool _resettlingNeeded = false;

  void reset() {
    _restore.clear();
    _focusModal = 0;
    _resettlingNeeded = false;
  }

  /// Resets opener state when [epoch] changes and returns the sanitized `focusedBefore` id.
  int onEpoch(int epoch, int focusedBefore) {
    if (_lastSceneEpoch != 0 && epoch != _lastSceneEpoch) {
      reset();
      _lastSceneEpoch = epoch;
      return 0;
    }
    _lastSceneEpoch = epoch;
    return focusedBefore;
  }

  void settle({
    required int focusedBefore,
    required bool Function() isDisposed,
    required int Function() focusedNode,
    required void Function(int) setFocusedNode,
    required T Function<T>(T Function(NvSceneTree) read) withTree,
    required ({int target, int flags})? Function() focusTraverseFirst,
    required void Function() tickOnScroll,
  }) {
    if (isDisposed()) return;
    withTree((t) => _restore.update(t.s.overlays, focusedBefore));
    if (_settling) {
      _resettlingNeeded = true;
      return;
    }
    _settling = true;
    try {
      for (var hops = 0; hops < 8 && !isDisposed(); hops++) {
        _resettlingNeeded = false;
        final (:step, :modal) = withTree((t) => (
              step: _restore.settle(t.s, focusedNode()),
              modal: t.s.facts.topmostModal,
            ));
        final modalChanged = modal != _focusModal;
        _focusModal = modal;
        switch (step.action) {
          case OverlayFocusAction.keep:
            break;
          case OverlayFocusAction.restore:
            setFocusedNode(step.node);
          case OverlayFocusAction.blur:
            setFocusedNode(0);
          case OverlayFocusAction.trap:
            if (!modalChanged && focusedNode() == 0) break;
            final outcome = focusTraverseFirst();
            if (outcome == null) return;
            if ((outcome.flags & nvFocusTraverseOutScrolled) != 0) tickOnScroll();
            if (isDisposed()) return;
            if (outcome.target != 0) {
              setFocusedNode(outcome.target);
            } else if (focusedNode() != 0 && !withTree((t) => t.s.overlays.inActiveLayer(focusedNode()))) {
              setFocusedNode(0);
            }
        }
        if (!_resettlingNeeded) break;
      }
    } finally {
      _settling = false;
      _resettlingNeeded = false;
    }
  }
}
