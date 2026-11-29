/// Tree queries shared by painting, hit-testing, scrolling, and semantics over one borrowed
/// [SceneReader] frame: paint order (`z_index`), clipping, `display: none`, visual rects
/// (published rects are pre-scroll; ancestors' scroll shifts are subtracted here), and point
/// queries. Valid only inside the `withScene` scope that produced the reader.
library;

import 'dart:typed_data' show Uint32List;
import 'dart:ui' show Offset, Rect, Size;

import 'package:nve_host/nve_host.dart';

/// Visit marks of one recursive tree walk: [enter] admits each live slot once, so a corrupt frame
/// whose children slab forms a cycle (or lists one child twice) ends after at most
/// `nodeCapacity` visits instead of hanging the UI isolate.
final class NveTreeWalk {
  /// Reusable marks: keep one per walker (painter, semantics, hit testing) and pass it to
  /// [NveSceneTree.walk]; each walk bumps an epoch instead of allocating or clearing.
  NveTreeWalk();

  Uint32List _seen = Uint32List(0);
  int _capacity = 0;
  int _epoch = 0;

  void _begin(int capacity) {
    if (_seen.length < capacity) {
      _seen = Uint32List(capacity);
      _epoch = 0;
    }
    _capacity = capacity;
    if (++_epoch > 0xFFFFFFFF) {
      _seen.fillRange(0, _seen.length, 0);
      _epoch = 1;
    }
  }

  /// `true` the first time [index] (a valid slot) is entered in this walk.
  bool enter(int index) {
    if (index <= 0 || index >= _capacity || _seen[index] == _epoch) {
      return false;
    }
    _seen[index] = _epoch;
    return true;
  }
}

/// How a pointer press interacts with open top-layer overlays.
enum TopLayerPressAction { passThrough, dismiss, blockedByModal }

final class NveSceneTree {
  NveSceneTree(this.s)
      : visual = s.findTable(VisualTable.key),
        layout = s.findTable(LayoutTable.key),
        scroll = s.findTable(ScrollTable.key),
        interaction = s.findTable(InteractionTable.key),
        overlay = s.findTable(OverlayTable.key);

  final SceneReader s;
  final TableReader? visual;
  final TableReader? layout;
  final TableReader? scroll;
  final TableReader? interaction;
  final TableReader? overlay;

  /// Root slot index, or `-1` before the first published frame.
  int get root => s.indexOf(rootNodeId);

  /// Visit marks for one recursive walk over this frame: [reuse] (re-armed in O(1), no
  /// allocation once sized) or a fresh one.
  NveTreeWalk walk([NveTreeWalk? reuse]) => (reuse ?? NveTreeWalk()).._begin(s.nodeCapacity);

  /// Published (pre-scroll) rect of [index].
  Rect rectOf(int index) => Rect.fromLTWH(s.x(index), s.y(index), s.width(index), s.height(index));

  /// Scroll shift [index] applies to its children.
  Offset scrollShift(int index) {
    final (x, y) = s.scrollShift(index);
    return Offset(x, y);
  }

  /// On-screen rect of [index]: its published rect minus every ancestor's scroll shift, stopping
  /// at any open top-layer overlay root so hoisted subtrees resolve in viewport coordinates.
  Rect visualRect(int index) {
    var shift = Offset.zero;
    var cur = index;
    for (var depth = 0; cur > 0 && depth < s.nodeCapacity; depth++) {
      if (s.findOverlay(s.nodeId(cur)) case final ov?) {
        final base = rectOf(cur);
        return rectOf(index).shift(Offset(ov.x - base.left, ov.y - base.top) - shift);
      }
      final p = s.indexOf(s.parentId(cur));
      if (p <= 0 || p == cur) break;
      shift += scrollShift(p);
      cur = p;
    }
    return rectOf(index).shift(-shift);
  }

  /// `true` when [index] carries an `Overlay` table (open overlays render in Pass 2; closed
  /// overlays are omitted everywhere).
  bool hasOverlay(int index) => s.rowOf(overlay, index) >= 0;

  bool isDisplayNone(int index) {
    final row = s.rowOf(layout, index);
    return row >= 0 && layout!.enumValue(row, LayoutTable.display) == NveDisplay.none;
  }

  /// `Visual.overflow_x / overflow_y` clips children.
  bool clipsChildren(int index) {
    final row = s.rowOf(visual, index);
    return row >= 0 &&
        (visual!.enumValue(row, VisualTable.overflowX) != NveOverflow.visible ||
            visual!.enumValue(row, VisualTable.overflowY) != NveOverflow.visible);
  }

  bool isScrollContainer(int index) => s.rowOf(scroll, index) >= 0;

  /// `Interaction` listener bitmask (`NveInteractionEventSet`) of [index] (`0` when absent or disabled).
  int eventMask(int index) {
    final row = s.rowOf(interaction, index);
    if (row < 0 || interaction!.boolean(row, InteractionTable.disabled)) {
      return 0;
    }
    return interaction!.eventMask(row, InteractionTable.eventsWord);
  }

  /// Live child slot indices of [index] in paint order (stable `z_index` sort when any is set).
  /// Paragraph roots own their inline subtree through compiled runs, so they expose no box children,
  /// and inline descendants are never traversed as separate boxes.
  List<int> paintOrder(int index) {
    if (s.paragraphSlot(index) >= 0) {
      return const <int>[];
    }
    final ids = s.children(index);
    final out = <int>[];
    var anyZ = false;
    for (final id in ids) {
      final i = s.indexOf(id);
      if (i > 0 && !s.isInline(i) && !hasOverlay(i)) {
        out.add(i);
        anyZ = anyZ || zIndex(i) != 0;
      }
    }
    if (anyZ && out.length > 1) {
      final order = List<int>.generate(out.length, (i) => i);
      order.sort((a, b) {
        final z = zIndex(out[a]).compareTo(zIndex(out[b]));
        return z != 0 ? z : a.compareTo(b);
      });
      return [for (final i in order) out[i]];
    }
    return out;
  }

  int zIndex(int index) {
    final row = s.rowOf(visual, index);
    return row < 0 ? 0 : (visual!.optI32(row, VisualTable.zIndex) ?? 0);
  }

  /// Deepest node under [point] (surface coordinates) for which [accept] holds, honoring
  /// top-layer overlay z-order, modal/scrim isolation, `display: none`, child clipping, scroll
  /// shifts, and reverse paint order.
  int? deepestAt(Offset point, bool Function(int index) accept, {NveTreeWalk? walk}) {
    final w = this.walk(walk);
    final ovCount = s.overlayCount;
    for (var k = ovCount - 1; k >= 0; k--) {
      final ov = s.overlayAt(k);
      final ovIdx = s.indexOf(ov.nodeId);
      if (ovIdx <= 0) continue;
      final base = rectOf(ovIdx);
      final ovShift = Offset(base.left - ov.x, base.top - ov.y);
      final hit = _deepestAt(w, ovIdx, point, ovShift, accept);
      if (hit != null) {
        return hit;
      }
      final ovRect = Rect.fromLTWH(ov.x, ov.y, ov.width, ov.height);
      if (ovRect.contains(point) || ov.isModal || ov.hasBackdropScrim) {
        return null;
      }
    }
    final r = root;
    return r < 0 ? null : _deepestAt(w, r, point, Offset.zero, accept);
  }

  bool _containsOverlayHit(NveTreeWalk w, OverlayItem ov, Offset point) {
    if (Rect.fromLTWH(ov.x, ov.y, ov.width, ov.height).contains(point)) {
      return true;
    }
    final ovIdx = s.indexOf(ov.nodeId);
    if (ovIdx <= 0) return false;
    final base = rectOf(ovIdx);
    return _deepestAt(w, ovIdx, point, Offset(base.left - ov.x, base.top - ov.y), (_) => true) != null;
  }

  /// Evaluates a pointer press at [point] against open top-layer overlays (top -> bottom).
  ({TopLayerPressAction action, int? nodeId}) evaluateTopLayerPress(Offset point, {NveTreeWalk? walk}) {
    final ovCount = s.overlayCount;
    if (ovCount == 0) {
      return (action: TopLayerPressAction.passThrough, nodeId: null);
    }
    final w = this.walk(walk);
    for (var k = ovCount - 1; k >= 0; k--) {
      final ov = s.overlayAt(k);
      if (_containsOverlayHit(w, ov, point)) {
        return (action: TopLayerPressAction.passThrough, nodeId: null);
      }
      if (ov.isModal) {
        return ov.lightDismiss
            ? (action: TopLayerPressAction.dismiss, nodeId: ov.nodeId)
            : (action: TopLayerPressAction.blockedByModal, nodeId: ov.nodeId);
      }
      if (ov.lightDismiss) {
        return (action: TopLayerPressAction.dismiss, nodeId: ov.nodeId);
      }
    }
    return (action: TopLayerPressAction.passThrough, nodeId: null);
  }

  /// `true` when [point] lands on a modal or scrim backdrop that blocks background scroll.
  bool isBlockedByModalBackdrop(Offset point, {NveTreeWalk? walk}) {
    final ovCount = s.overlayCount;
    if (ovCount == 0) return false;
    final w = this.walk(walk);
    for (var k = ovCount - 1; k >= 0; k--) {
      final ov = s.overlayAt(k);
      if (_containsOverlayHit(w, ov, point)) {
        return false;
      }
      if (ov.isModal || ov.hasBackdropScrim) {
        return true;
      }
    }
    return false;
  }

  /// Raw `NodeId` of the topmost Escape-dismissible open overlay (modal or light-dismiss; never
  /// `MANUAL` toasts), or `null` when none.
  int? get topmostDismissibleOverlayId {
    for (var k = s.overlayCount - 1; k >= 0; k--) {
      final ov = s.overlayAt(k);
      if (ov.isModal || ov.lightDismiss) {
        return ov.nodeId;
      }
    }
    return null;
  }

  int? _deepestAt(NveTreeWalk w, int index, Offset point, Offset shift, bool Function(int index) accept) {
    if (!w.enter(index) || isDisplayNone(index)) {
      return null;
    }
    final rect = rectOf(index).shift(-shift);
    final inside = rect.contains(point);
    if (!inside && clipsChildren(index)) {
      return null;
    }
    final kids = paintOrder(index);
    final childShift = shift + scrollShift(index);
    for (var i = kids.length - 1; i >= 0; i--) {
      final hit = _deepestAt(w, kids[i], point, childShift, accept);
      if (hit != null) {
        return hit;
      }
    }
    return inside && accept(index) ? index : null;
  }

  /// Extent of [index]'s children measured from its own origin (scroll content size).
  Size contentSize(int index) {
    final box = rectOf(index);
    var w = box.width, h = box.height;
    for (final child in paintOrder(index)) {
      final r = rectOf(child);
      w = r.right - box.left > w ? r.right - box.left : w;
      h = r.bottom - box.top > h ? r.bottom - box.top : h;
    }
    return Size(w, h);
  }
}
