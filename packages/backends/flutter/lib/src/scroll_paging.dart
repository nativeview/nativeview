/// Paging scroll settle coordinator for [NvCanvasController].
/// Tracks user drag/wheel/pan-zoom scroll gestures, snaps `Scroll::paging` containers to the
/// nearest viewport page on settle, suppresses programmatic `requested_scroll_seq` updates, and
/// emits [RuntimeEvent.scrollSnap] only when `paging`, subscribed, and subtree-enabled.
library;

import 'dart:async' show Timer;
import 'dart:ui' show Offset;

import 'package:nativeview_host/nativeview_host.dart';

import 'scene_tree.dart';

/// Host hooks supplied by [NvCanvasController] (or a widget-test controller) to drive paging snap.
final class NvScrollPagingHost {
  const NvScrollPagingHost({
    required this.isDisposed,
    required this.isAbsorbingFrame,
    required this.hasScheduledTick,
    required this.withTree,
    required this.scrollBy,
    required this.dispatch,
    required this.tick,
    required this.nowUs,
  });

  final bool Function() isDisposed;
  final bool Function() isAbsorbingFrame;
  final bool Function() hasScheduledTick;
  final T Function<T>(T Function(NvSceneTree tree) read) withTree;
  final (double x, double y)? Function(int nodeId, double dx, double dy) scrollBy;
  final void Function(List<RuntimeEvent> events) dispatch;
  final void Function() tick;
  final int Function() nowUs;
}

/// Manages paging snap state and debounce timers for one surface controller.
final class NvScrollPagingCoordinator {
  NvScrollPagingCoordinator(this._host);

  static const Duration wheelSettleDelay = Duration(milliseconds: 60);
  static final Expando<NvScrollPagingCoordinator> _byController = Expando<NvScrollPagingCoordinator>('scrollPaging');

  /// Associates [coordinator] with [controller] via a weak [Expando] so `implements NvCanvasController`
  /// test doubles remain unaffected.
  static void attach(Object controller, NvScrollPagingCoordinator coordinator) {
    _byController[controller] = coordinator;
  }

  /// Returns the coordinator attached to [controller], or `null`.
  static NvScrollPagingCoordinator? of(Object controller) => _byController[controller];

  final NvScrollPagingHost _host;
  final Map<int, Offset> _dragStartOffsets = <int, Offset>{};
  bool _awaitingDragSettle = false;
  int? _deferredDragSettleNode;
  Offset? _deferredDragOrigin;
  final Map<int, Offset> _wheelStartOffsets = <int, Offset>{};
  int? _pendingWheelNode;
  Timer? _settleTimer;
  Map<int, int> _lastRequestedSeq = <int, int>{};
  int? _lastSceneEpoch;

  int? get pendingNode => _pendingWheelNode;
  bool get hasPendingTimer => _settleTimer?.isActive ?? false;

  void cancelTimer() {
    _settleTimer?.cancel();
    _settleTimer = null;
  }

  void cancelNode(int nodeId) {
    if (_pendingWheelNode == nodeId) {
      _pendingWheelNode = null;
      cancelTimer();
    }
    if (_deferredDragSettleNode == nodeId) {
      _deferredDragSettleNode = null;
      _deferredDragOrigin = null;
    }
    _wheelStartOffsets.remove(nodeId);
    _dragStartOffsets.remove(nodeId);
    if (_dragStartOffsets.isEmpty) _awaitingDragSettle = false;
  }

  void cancelPending() {
    _pendingWheelNode = null;
    _deferredDragSettleNode = null;
    _deferredDragOrigin = null;
    _wheelStartOffsets.clear();
    _dragStartOffsets.clear();
    _awaitingDragSettle = false;
    cancelTimer();
  }

  void finishTick({required bool frameChanged}) {
    if (!frameChanged && _awaitingDragSettle) {
      _dragStartOffsets.clear();
      _awaitingDragSettle = false;
    }
  }

  void reset() {
    cancelPending();
    _lastRequestedSeq.clear();
    _lastSceneEpoch = null;
  }

  void _capturePagingOffsetsInto(Map<int, Offset> dest, {bool keepExisting = false}) {
    if (_host.isDisposed()) return;
    _host.withTree((t) {
      final scroll = t.scroll;
      if (scroll == null || scroll.rowCount == 0) return;
      for (var r = 0; r < scroll.rowCount; r++) {
        final id = scroll.owner(r);
        if (id == 0 || (keepExisting && dest.containsKey(id))) continue;
        final i = t.s.indexOf(id);
        if (i <= 0 || t.isDisplayNone(i) || !t.hasScrollSnap(i) || t.isSubtreeDisabled(i)) continue;
        dest[id] = t.scrollShift(i);
      }
    });
  }

  void onPointerSample(RuntimeEvent sample) {
    final kind = sample.interaction;
    if (kind == NvInteractionEvent.pointerDown) {
      if (_dragStartOffsets.isEmpty) {
        _capturePagingOffsetsInto(_dragStartOffsets);
      }
    } else if (kind == NvInteractionEvent.pointerUp || kind == NvInteractionEvent.pointerCancel) {
      if (_dragStartOffsets.isNotEmpty) {
        _awaitingDragSettle = true;
      }
    }
  }

  void beforeWheel() {
    _capturePagingOffsetsInto(_wheelStartOffsets, keepExisting: true);
  }

  void afterWheel(int targetNodeId, {required bool consumed}) {
    if (!consumed) {
      if (!hasPendingTimer) _wheelStartOffsets.clear();
      return;
    }
    if (_wheelStartOffsets.isEmpty) return;
    final candidate = _host.withTree((t) {
      var cur = t.s.indexOf(targetNodeId), depth = 0;
      while (cur > 0 && cur < t.s.nodeCapacity && t.s.isLive(cur) && depth < t.s.nodeCapacity) {
        final id = t.s.nodeId(cur);
        if (_wheelStartOffsets.containsKey(id)) return id;
        if (t.isTopLayerRoot(cur)) break;
        final pid = t.s.parentId(cur);
        if (pid == 0) break;
        final next = t.s.indexOf(pid);
        if (next <= 0 || next == cur) break;
        cur = next;
        depth++;
      }
      return null;
    });
    if (candidate == null) {
      if (!hasPendingTimer) _wheelStartOffsets.clear();
      return;
    }
    scheduleSnap(candidate);
  }

  void scheduleSnap(int nodeId, {Duration delay = wheelSettleDelay}) {
    if (_host.isDisposed() || nodeId == 0) return;
    cancelTimer();
    _pendingWheelNode = nodeId;
    _settleTimer = Timer(delay, () {
      _settleTimer = null;
      settlePending();
    });
  }

  void endPanZoom() {
    if (_host.isDisposed()) return;
    if (_pendingWheelNode != null || _wheelStartOffsets.isNotEmpty) {
      if (_host.hasScheduledTick()) _host.tick();
      settlePending();
    }
  }

  /// Syncs epoch and programmatic `requested_scroll_seq` changes; settles a completed drag if one
  /// moved a paging container.
  void syncAfterFrame() {
    if (_host.isDisposed()) return;
    int? dragMoved;
    Offset? dragOrigin;
    _host.withTree((t) {
      final epoch = t.s.sceneEpoch;
      if (_lastSceneEpoch != null && _lastSceneEpoch != epoch) {
        reset();
      }
      _lastSceneEpoch = epoch;
      final scroll = t.scroll;
      if (scroll == null || scroll.rowCount == 0) {
        _lastRequestedSeq.clear();
        cancelPending();
        return;
      }
      final live = <int, int>{};
      for (var r = 0; r < scroll.rowCount; r++) {
        final id = scroll.owner(r);
        if (id == 0) continue;
        final i = t.s.indexOf(id);
        if (i <= 0) continue;
        final seq = t.scrollRequestedSeq(i);
        live[id] = seq;
        final prev = _lastRequestedSeq[id];
        if (prev != null && prev != seq) {
          cancelNode(id);
        }
      }
      if (_pendingWheelNode case final p? when !live.containsKey(p)) {
        cancelNode(p);
      }
      _lastRequestedSeq = live;

      if (_awaitingDragSettle) {
        for (final entry in _dragStartOffsets.entries) {
          final i = t.s.indexOf(entry.key);
          if (i <= 0 || t.isDisplayNone(i) || !t.hasScrollSnap(i) || t.isSubtreeDisabled(i)) continue;
          final cur = t.scrollShift(i);
          if ((cur.dx - entry.value.dx).abs() > 0.5 || (cur.dy - entry.value.dy).abs() > 0.5) {
            dragMoved = entry.key;
            dragOrigin = entry.value;
            break;
          }
        }
        _dragStartOffsets.clear();
        _awaitingDragSettle = false;
      }
    });
    if (dragMoved != null && !_host.isDisposed()) {
      if (_host.isAbsorbingFrame()) {
        _deferredDragSettleNode = dragMoved;
        _deferredDragOrigin = dragOrigin;
      } else {
        settleNode(dragMoved!, origin: dragOrigin);
      }
    }
  }

  /// Runs a drag settle deferred out of `_absorbFrame` so post-`on_scroll` ticks observe the new scene.
  void flushDeferredDragSettle() {
    final nodeId = _deferredDragSettleNode;
    final origin = _deferredDragOrigin;
    _deferredDragSettleNode = null;
    _deferredDragOrigin = null;
    if (nodeId != null && !_host.isDisposed()) {
      settleNode(nodeId, origin: origin);
    }
  }

  bool settlePending() {
    cancelTimer();
    if (_host.isDisposed()) return false;
    if (_host.hasScheduledTick()) _host.tick();
    if (_host.isDisposed()) return false;
    final tracked = Map<int, Offset>.of(_wheelStartOffsets);
    final fallback = _pendingWheelNode;
    _wheelStartOffsets.clear();
    _pendingWheelNode = null;

    int? target;
    Offset? origin;
    if (tracked.isNotEmpty) {
      final hit = _host.withTree((t) {
        for (final entry in tracked.entries) {
          final i = t.s.indexOf(entry.key);
          if (i <= 0 || t.isDisplayNone(i) || !t.hasScrollSnap(i) || t.isSubtreeDisabled(i)) continue;
          final cur = t.scrollShift(i);
          if ((cur.dx - entry.value.dx).abs() > 0.5 || (cur.dy - entry.value.dy).abs() > 0.5) {
            return (entry.key, entry.value);
          }
        }
        return null;
      });
      target = hit?.$1;
      origin = hit?.$2;
    } else {
      target = fallback;
    }
    return target != null && settleNode(target, origin: origin);
  }

  bool settleNode(int nodeId, {Offset? origin}) {
    cancelNode(nodeId);
    if (_host.isDisposed() || nodeId == 0) return false;
    final info = _host.withTree((t) {
      final i = t.s.indexOf(nodeId);
      if (i <= 0 || t.isDisplayNone(i) || !t.isScrollContainer(i) || !t.hasScrollSnap(i) || t.isSubtreeDisabled(i)) {
        return null;
      }
      final cur = t.scrollShift(i);
      final start = origin ?? cur;
      final snap = t.resolveSceneScrollSnap(
        i,
        currentX: start.dx,
        currentY: start.dy,
        projectedX: cur.dx,
        projectedY: cur.dy,
      );
      return (
        snap: snap,
        content: t.contentSize(i),
        cur: cur,
        seq: t.scrollRequestedSeq(i),
        hasItemSnap: t.scrollSnapAxis(i) != NvScrollSnapAxis.none,
        paging: t.scrollPaging(i),
      );
    });
    if (info == null) return false;
    final snap = info.snap;
    var finalX = snap.x, finalY = snap.y;
    var acted = false;
    if ((snap.x - info.cur.dx).abs() > 0.5 || (snap.y - info.cur.dy).abs() > 0.5) {
      final moved = _host.scrollBy(nodeId, snap.x - info.cur.dx, snap.y - info.cur.dy);
      if (moved == null) return false;
      finalX = moved.$1;
      finalY = moved.$2;
      _host.dispatch([
        RuntimeEvent.scroll(nodeId, finalX, finalY, info.content.width, info.content.height,
            timestampUs: _host.nowUs()),
      ]);
      if (!_host.isDisposed() && !_host.isAbsorbingFrame()) _host.tick();
      acted = true;
    }
    if (_host.isDisposed()) return acted;
    final shouldEmit = _host.withTree((t) {
      final i = t.s.indexOf(nodeId);
      final activeSnap = info.paging || (info.hasItemSnap && (snap.snappedX || snap.snappedY));
      return i > 0 &&
          !t.isDisplayNone(i) &&
          t.isScrollContainer(i) &&
          t.hasScrollSnap(i) &&
          activeSnap &&
          t.wantsScrollSnap(i) &&
          !t.isSubtreeDisabled(i) &&
          t.scrollRequestedSeq(i) == info.seq;
    });
    if (shouldEmit) {
      _host.dispatch([
        RuntimeEvent.scrollSnap(
          nodeId,
          finalX,
          finalY,
          info.content.width,
          info.content.height,
          itemIndexPlusOne: snap.itemIndexPlusOne,
          timestampUs: _host.nowUs(),
        ),
      ]);
      acted = true;
    }
    return acted;
  }
}
