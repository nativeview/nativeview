/// Top-layer focus bookkeeping matching `nv::host::OverlayFocusRestore` identically: remembers the
/// element focused when each overlay opened (its opener), restores focus to it when that overlay
/// closes with focus inside (nested overlays included), traps focus into the topmost modal, and
/// follows the focus moves of the engine.
library;

import '../generated/nv_abi_const.generated.dart' show nvFocusMovesBlur;
import 'focus_press.dart';
import 'reader.dart';

/// What a host does with focus after a scene sync ([OverlayFocusRestore.settle]).
enum OverlayFocusAction {
  /// Focus stays where it is.
  keep,

  /// Focus [OverlayFocusStep.node] (a closed overlay's live, active opener, or where the engine moved the focus).
  restore,

  /// Step focus into the topmost modal; if focus stays outside the active layer, blur.
  trap,

  /// Clear node focus: it sat inside a closed overlay (or was removed) with no modal open.
  blur,
}

final class OverlayFocusStep {
  const OverlayFocusStep(this.action, [this.node = 0]);

  static const OverlayFocusStep keep = OverlayFocusStep(OverlayFocusAction.keep);
  static const OverlayFocusStep trap = OverlayFocusStep(OverlayFocusAction.trap);
  static const OverlayFocusStep blur = OverlayFocusStep(OverlayFocusAction.blur);

  final OverlayFocusAction action;
  final int node;

  @override
  bool operator ==(Object other) => other is OverlayFocusStep && action == other.action && node == other.node;

  @override
  int get hashCode => Object.hash(action, node);

  @override
  String toString() => 'OverlayFocusStep($action, $node)';
}

/// Tree queries [OverlayFocusRestore.settle] needs (generation-checked in [SceneOverlayFocusTree]).
abstract interface class OverlayFocusTree {
  bool isLive(int node);

  /// Whether [node] is live and takes the focus (the `focusable` fact).
  bool isFocusable(int node);
  bool isWithin(int node, int ancestor);
}

/// [OverlayFocusTree] backed directly by a validated [SceneReader].
final class SceneOverlayFocusTree implements OverlayFocusTree {
  const SceneOverlayFocusTree(this.scene);

  final SceneReader scene;

  @override
  bool isLive(int node) => node != 0 && scene.indexOf(node) > 0;

  @override
  bool isFocusable(int node) => scene.isFocusable(node);

  @override
  bool isWithin(int node, int ancestor) => scene.overlays.isWithin(node, ancestor);
}

final class _TrackedOverlay {
  _TrackedOverlay(this.overlay, this.opener);

  final int overlay;
  int opener;
}

/// Top-layer focus bookkeeping matching `nv::host::OverlayFocusRestore` (allocation-free after
/// warm-up). Call [update] after every sync with the synced overlays and the focus before the sync;
/// call [settle] once the outermost sync finishes.
final class OverlayFocusRestore {
  final List<_TrackedOverlay> _open = <_TrackedOverlay>[];
  final List<_TrackedOverlay> _closed = <_TrackedOverlay>[];
  int _focusedBefore = 0;
  int _moves = 0;
  int _modal = 0;
  bool _pending = false;

  /// Opener focus returns to when the topmost tracked overlay closes (`0`: none).
  int get opener => _open.isEmpty ? 0 : _open.last.opener;

  void clear() {
    _open.clear();
    _closed.clear();
    _focusedBefore = 0;
    _moves = 0;
    _modal = 0;
    _pending = false;
  }

  /// Tracks an open [overlay]. One that closed and opens again before a [settle] keeps its opener.
  void _track(int overlay) {
    bool isIt(_TrackedOverlay tracked) => tracked.overlay == overlay;
    if (_open.any(isIt)) return;
    final again = _closed.indexWhere(isIt);
    _open.add(again < 0 ? _TrackedOverlay(overlay, _focusedBefore) : _closed.removeAt(again));
  }

  /// Records overlays opened and closed against [openOverlayIds] (back-to-front open overlays).
  void updateIds(Iterable<int> openOverlayIds, int focusedBefore) {
    if (!_pending) {
      _focusedBefore = focusedBefore;
    }
    _pending = true;
    final openSet = openOverlayIds is List<int> ? openOverlayIds : openOverlayIds.toList(growable: false);
    for (var i = _open.length - 1; i >= 0; i--) {
      if (openSet.contains(_open[i].overlay)) continue;
      _closed.add(_open.removeAt(i));
    }
    openSet.forEach(_track);
  }

  /// Records overlays opened and closed from a published [OverlaySlab].
  void update(OverlaySlab overlays, int focusedBefore) {
    if (!_pending) {
      _focusedBefore = focusedBefore;
    }
    _pending = true;
    for (var i = _open.length - 1; i >= 0; i--) {
      if (overlays.find(_open[i].overlay) >= 0) continue;
      _closed.add(_open.removeAt(i));
    }
    final n = overlays.count;
    for (var i = 0; i < n; i++) {
      _track(overlays.nodeId(i));
    }
  }

  /// Computes the focus move for [focused] (`0`: none) against [topmostModal] (`0`: none),
  /// [inActiveLayer], and [tree]. [movedTo] / [moves] are the `focus_target` / `focus_moves` facts. The
  /// first that applies: an element that asked for the focus since the last call (odd [moves]), the
  /// opener of an overlay that closed with the focus inside, and without an element that can have the focus
  /// any other focus move of the engine, or the trap of a modal. Without any focus, a modal only takes it
  /// when it opens.
  OverlayFocusStep settleRaw({
    required int topmostModal,
    required bool Function(int node) inActiveLayer,
    required int focused,
    required OverlayFocusTree tree,
    required int movedTo,
    required int moves,
  }) {
    _TrackedOverlay? closedHolding(int node) {
      if (node == 0) return null;
      for (final c in _closed) {
        if (tree.isWithin(node, c.overlay)) return c;
      }
      return null;
    }

    int resolve(int opener) {
      for (var hops = 0; hops <= _closed.length; hops++) {
        final c = closedHolding(opener);
        if (c == null) break;
        opener = c.opener;
      }
      return opener;
    }

    for (final e in _open) {
      e.opener = resolve(e.opener);
    }

    bool usable(int node) => node != 0 && tree.isLive(node) && closedHolding(node) == null && inActiveLayer(node);
    bool takes(int node) => usable(node) && tree.isFocusable(node);

    final before = _focusedBefore;
    final held = closedHolding(before);
    final lost = held != null || before == 0 || !tree.isLive(before);
    final targetOpener = held != null ? resolve(held.opener) : (_closed.isEmpty ? 0 : resolve(_closed.last.opener));

    final movesChanged = moves != _moves;
    _moves = moves;
    final blurAsked = movesChanged && (moves & nvFocusMovesBlur) != 0;
    final moved = movesChanged && (moves & nvFocusMovesBlur) == 0 && takes(movedTo);
    final modalOpened = topmostModal != _modal;
    _modal = topmostModal;

    var step = OverlayFocusStep.keep;
    if (moved && moves.isOdd) {
      step = OverlayFocusStep(OverlayFocusAction.restore, movedTo);
    } else if (blurAsked) {
      if (movedTo != 0 && focused == movedTo) step = OverlayFocusStep.blur;
    } else if (_closed.isNotEmpty && lost && takes(targetOpener)) {
      step = OverlayFocusStep(OverlayFocusAction.restore, targetOpener);
    } else if (moved && !takes(focused)) {
      step = OverlayFocusStep(OverlayFocusAction.restore, movedTo);
    } else if (!usable(focused) && (focused != 0 || (topmostModal != 0 && modalOpened))) {
      step = topmostModal != 0 ? OverlayFocusStep.trap : OverlayFocusStep.blur;
    }
    if (step.action == OverlayFocusAction.restore && step.node == focused) step = OverlayFocusStep.keep;

    _pending = false;
    _focusedBefore = 0;
    _closed.clear();
    return step;
  }

  /// Computes the focus move against a published [SceneReader].
  OverlayFocusStep settle(SceneReader scene, int focused) => settleRaw(
        topmostModal: scene.facts.topmostModal,
        inActiveLayer: scene.overlays.inActiveLayer,
        focused: focused,
        tree: SceneOverlayFocusTree(scene),
        movedTo: scene.facts.focusTarget,
        moves: scene.facts.focusMoves,
      );
}
