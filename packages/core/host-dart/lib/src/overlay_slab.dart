/// The frame's top-layer overlays (`NveSceneView::overlays`, back to front) and
/// their `top_layer_states` scene fact, validated once, plus the one overlay check that needs the
/// host's hit node: the pointer-press outcome ([topLayerPress]), the HTML "hide popovers until"
/// rule of the Rust reference `nve_layout::hide_popovers_until`, pinned by the generated
/// conformance vectors ([INV:top-layer-policy-conformance]). The topmost modal and the
/// close-request target are runtime scene facts ([SceneReader.facts]), never derived here. Items
/// are read by index, never decoded into objects.
///
/// The items and, while an overlay is open, the scene tree's parent links are copied at
/// construction (the links into a grow-only [TopLayerTreeScratch] a session reuses for every
/// frame), so [OverlaySlab.pressOutcome] / [OverlaySlab.isWithin] stay valid after the zero-copy
/// frame is released (`RuntimeSession.withScene`), until the next slab built over the same
/// scratch. [OverlaySlab.topLayerState] and
/// [OverlaySlab.resolveVisualOffset] read the frame and are valid only while it is.
library;

import 'dart:typed_data';

import 'generated/nve_abi_const.generated.dart'
    show
        nveOverlayFlagBackdropScrim,
        nveOverlayFlagLightDismiss,
        nveOverlayFlagMask,
        nveOverlayFlagModal,
        nveOverlayItemSize,
        nveOverlayLayerMax,
        nveTopLayerStateHoisted,
        nveTopLayerStateNone;
import 'scene_reader.dart' show SceneErrorKind, SceneException, SceneReader;

/// `u32` words per `NveOverlayItem`.
const int overlayItemWords = nveOverlayItemSize ~/ 4;

// Word layout of `NveOverlayItem`: node_id, x, y, width, height, flags | layer << 16 | pad << 24,
// backdrop_color, anchor_node_id.
const int _wNode = 0, _wX = 1, _wY = 2, _wW = 3, _wH = 4, _wBits = 5, _wColor = 6, _wAnchor = 7;

/// Outcome kind of [topLayerPress].
enum OverlayPress {
  /// No open overlay reacts; the press reaches the scene.
  none,

  /// The press lands inside an open overlay or on an active anchor.
  inside,

  /// Send `close` to every dismissed overlay, one batch.
  lightDismiss,

  /// Outside a modal without light dismiss: the press is swallowed.
  blockedByModal,
}

/// The decision of [topLayerPress]: `target` is the backmost overlay a light dismiss closes (`0`
/// otherwise); `modalBarrier` means the press must not reach anything below (a modal stopped it).
typedef TopLayerPress = ({OverlayPress outcome, int target, bool modalBarrier});

/// Inclusive scene-tree containment: [isWithin] is `true` when `node` is `ancestor` or lies within
/// its subtree.
abstract interface class TopLayerTree {
  bool isWithin(int node, int ancestor);
}

/// The "hide popovers until" outcome of a primary pointer DOWN at viewport `(x, y)` on hit node
/// [hit] (`0`: none; the deepest painted node) over the `NveOverlayItem` words of [items] (back to
/// front), with the `topmost_modal` fact [topmostModal] (`0`, or a node not open: none; the MODAL
/// flags are never read). Only
/// light-dismiss overlays and the topmost modal take part; a manual overlay never stops the walk
/// and never closes, but a press inside it lands in an open overlay (`inside` when nothing closes,
/// never blocked by the modal below it). The walk stops at the first overlay taking part that
/// contains the press (hit within it, or inside its box), at the first light-dismiss overlay whose
/// active anchor holds the hit (an anchor made inert by a modal is no anchor), and at the topmost
/// modal. [dismiss] receives every overlay to close, front to back.
TopLayerPress topLayerPress(Uint32List items, int topmostModal, double x, double y, int hit, TopLayerTree tree,
    [void Function(int nodeId)? dismiss]) {
  final f = Float32List.sublistView(items);
  final count = items.length ~/ overlayItemWords;
  int flags(int i) => items[i * overlayItemWords + _wBits] & 0xFFFF;
  int node(int i) => items[i * overlayItemWords + _wNode];
  bool within(int n) => hit != 0 && n != 0 && tree.isWithin(hit, n);
  var modal = count;
  for (var i = count - 1; topmostModal != 0 && i >= 0; i--) {
    if (node(i) == topmostModal) {
      modal = i;
      break;
    }
  }
  bool hitActive() {
    for (var i = modal; i < count; i++) {
      if (within(node(i))) return true;
    }
    return modal == count;
  }

  var from = count;
  var barrier = false;
  var inside = false;
  for (var i = count - 1; i >= 0; i--) {
    final b = i * overlayItemWords;
    final light = flags(i) & nveOverlayFlagLightDismiss != 0;
    final rx = f[b + _wX], ry = f[b + _wY], w = f[b + _wW], h = f[b + _wH];
    final contained = within(node(i)) || (w > 0 && h > 0 && x >= rx && y >= ry && x <= rx + w && y <= ry + h);
    if (i != modal && !light) {
      inside = inside || contained;
      continue;
    }
    if (contained) {
      inside = true;
      break;
    }
    if (i == modal) {
      barrier = !inside;
      if (light) from = i;
      break;
    }
    if (within(items[b + _wAnchor]) && hitActive()) {
      inside = true;
      break;
    }
    from = i;
  }
  if (from == count) {
    final outcome = barrier ? OverlayPress.blockedByModal : (inside ? OverlayPress.inside : OverlayPress.none);
    return (outcome: outcome, target: 0, modalBarrier: barrier);
  }
  for (var i = count - 1; i >= from; i--) {
    if (flags(i) & nveOverlayFlagLightDismiss != 0) dismiss?.call(node(i));
  }
  return (outcome: OverlayPress.lightDismiss, target: node(from), modalBarrier: barrier);
}

/// Grow-only buffers for an [OverlaySlab]'s scene-tree capture (live node id and parent id per
/// slot), reused across one session's frames: no per-frame `nodeCapacity` allocation while an
/// overlay is open. A slab captured into it is valid until the next slab captured into it.
final class TopLayerTreeScratch {
  Uint32List _ids = Uint32List(0);
  Uint32List _parents = Uint32List(0);
}

final class OverlaySlab implements TopLayerTree {
  /// Validates [overlays] (whole `NveOverlayItem` words) against [scene]'s rows and its
  /// `top_layer_states` scene fact (already validated by `SceneFacts.resolve`); throws
  /// [SceneException] on the first invalid entry. The tree capture goes into [treeScratch]
  /// (a fresh one when `null`).
  OverlaySlab(this._scene, Uint32List overlays, Uint8List topLayerStates, this._topmostModal,
      [TopLayerTreeScratch? treeScratch])
      : _items = overlays.isEmpty ? overlays : Uint32List.fromList(overlays),
        _states = topLayerStates {
    if (overlays.length % overlayItemWords != 0) {
      throw SceneException(
          SceneErrorKind.missingSlab, 'overlays has ${overlays.length} words, not a multiple of $overlayItemWords');
    }
    final cap = _scene.nodeCapacity;
    if (count > 0 && _seen.length < cap) _seen = Uint32List(cap);
    if (++_stamp > 0xFFFFFFFF) {
      _seen.fillRange(0, _seen.length, 0);
      _stamp = 1;
    }
    for (var i = 0; i < count; i++) {
      final b = i * overlayItemWords;
      final nid = _items[b + _wNode];
      final index = _scene.indexOf(nid);
      if (index < 0) _invalid(i, 'node $nid not live or stale generation');
      if (_seen[index] == _stamp) _invalid(i, 'duplicates node $nid');
      _seen[index] = _stamp;
      final anchor = _items[b + _wAnchor];
      if (anchor != 0 && _scene.indexOf(anchor) < 0) _invalid(i, 'anchor $anchor not live or stale generation');
      final x = _itemsF[b + _wX], y = _itemsF[b + _wY], w = _itemsF[b + _wW], h = _itemsF[b + _wH];
      if (!x.isFinite || !y.isFinite || !w.isFinite || !h.isFinite || w < 0 || h < 0) _invalid(i, 'invalid rect');
      final bits = _items[b + _wBits];
      if (((bits >>> 16) & 0xFF) > nveOverlayLayerMax || (bits >>> 24) != 0 || (bits & 0xFFFF & ~nveOverlayFlagMask) != 0) {
        _invalid(i, 'invalid flags/layer/pad');
      }
      if (topLayerStates[index] != nveTopLayerStateHoisted) {
        throw SceneException(SceneErrorKind.invalidTopLayerState, 'overlay $i node $nid not hoisted');
      }
    }
    if (count > 0) {
      final s = treeScratch ?? TopLayerTreeScratch();
      if (s._ids.length < cap) {
        s._ids = Uint32List(cap);
        s._parents = Uint32List(cap);
      }
      _treeIds = s._ids;
      _treeParents = s._parents;
      _treeLen = cap;
      for (var i = 0; i < cap; i++) {
        final live = i > 0 && _scene.isLive(i);
        _treeIds[i] = live ? _scene.nodeId(i) : 0;
        _treeParents[i] = live ? _scene.parentId(i) : 0;
      }
    }
  }

  final SceneReader _scene;
  final Uint32List _items;
  late final Float32List _itemsF = Float32List.sublistView(_items);
  final Uint8List _states;

  /// The `topmost_modal` fact the press reads (`0`: none), captured with the items.
  final int _topmostModal;

  /// Captured live node id per slot (`0`: dead) and its parent id, while an overlay is open.
  Uint32List _treeIds = Uint32List(0);
  Uint32List _treeParents = Uint32List(0);

  /// Slots of the capture (the scratch may be longer, from a bigger earlier frame).
  int _treeLen = 0;

  static Never _invalid(int i, String why) => throw SceneException(SceneErrorKind.invalidOverlay, 'overlay $i $why');

  /// Per-slot validation stamps shared by every slab: duplicate ids are rejected in O(n) without
  /// clearing.
  static Uint32List _seen = Uint32List(0);
  static int _stamp = 0;

  // ---- items (back to front) ---------------------------------------------------------------

  int get count => _items.length ~/ overlayItemWords;

  int nodeId(int i) => _items[_at(i) + _wNode];

  /// Viewport-space origin and size (logical points).
  double x(int i) => _itemsF[_at(i) + _wX];
  double y(int i) => _itemsF[_at(i) + _wY];
  double width(int i) => _itemsF[_at(i) + _wW];
  double height(int i) => _itemsF[_at(i) + _wH];

  /// `NVE_OVERLAY_FLAG_*` bits.
  int flags(int i) => _items[_at(i) + _wBits] & 0xFFFF;

  /// `NVE_OVERLAY_LAYER_*`.
  int layer(int i) => (_items[_at(i) + _wBits] >>> 16) & 0xFF;

  /// Scrim color, RGBA8888 `r | g<<8 | b<<16 | a<<24`; painted only with [hasBackdropScrim].
  int backdropColor(int i) => _items[_at(i) + _wColor];

  /// [backdropColor] as ARGB8888 (`dart:ui` `Color`).
  int backdropArgb(int i) {
    final c = backdropColor(i);
    return (c & 0xFF00FF00) | ((c & 0xFF) << 16) | ((c >>> 16) & 0xFF);
  }

  /// Live `NodeId` of the resolved anchor, `0` when unanchored.
  int anchorNodeId(int i) => _items[_at(i) + _wAnchor];

  bool isModal(int i) => flags(i) & nveOverlayFlagModal != 0;
  bool hasBackdropScrim(int i) => flags(i) & nveOverlayFlagBackdropScrim != 0;
  bool lightDismiss(int i) => flags(i) & nveOverlayFlagLightDismiss != 0;

  int _at(int i) {
    if (i < 0 || i >= count) throw RangeError('overlay $i outside $count');
    return i * overlayItemWords;
  }

  // ---- policy ------------------------------------------------------------------------------

  /// Index of open overlay [nodeId], or `-1`.
  int find(int nodeId) {
    if (nodeId == 0) return -1;
    final n = count;
    for (var i = 0; i < n; i++) {
      if (_items[i * overlayItemWords + _wNode] == nodeId) return i;
    }
    return -1;
  }

  /// O(1) `NVE_TOP_LAYER_STATE_*` of packed [nodeId]: `HOISTED` for an open top-layer root,
  /// `HIDDEN` for a closed overlay root (its subtree stays alive but hidden), `NONE` otherwise and
  /// for stale or out-of-range ids. Hosts never walk ancestors.
  int topLayerState(int nodeId) {
    final index = _scene.indexOf(nodeId);
    return index <= 0 ? nveTopLayerStateNone : _states[index];
  }

  /// Inclusive containment over the captured tree (valid after the frame is released). O(depth).
  @override
  bool isWithin(int node, int ancestor) {
    var cur = node;
    for (var depth = 0; cur != 0 && depth <= _treeLen; depth++) {
      final idx = cur & 0xFFFFFF;
      if (idx >= _treeLen || _treeIds[idx] != cur) return false;
      if (cur == ancestor) return true;
      cur = _treeParents[idx];
    }
    return false;
  }

  /// [topLayerPress] over the captured items, `topmost_modal` fact and tree; stateless.
  TopLayerPress pressOutcome(double x, double y, int hit, [void Function(int nodeId)? dismiss]) =>
      topLayerPress(_items, _topmostModal, x, y, hit, this, dismiss);

  /// Viewport-space offset of live slot [index]'s published (pre-scroll) rect: minus every
  /// scrolled ancestor's shift, re-based onto the published origin of the open top-layer root it
  /// is hoisted under. Written to [visualDx] / [visualDy] (no allocation).
  void resolveVisualOffset(int index) {
    var dx = 0.0, dy = 0.0;
    var cur = index;
    for (var depth = 0; cur > 0 && depth < _scene.nodeCapacity; depth++) {
      if (cur != index) {
        final (sx, sy) = _scene.scrollShift(cur);
        dx -= sx;
        dy -= sy;
      }
      final k = _states[cur] == nveTopLayerStateHoisted ? find(_scene.nodeId(cur)) : -1;
      if (k >= 0) {
        dx += x(k) - _scene.x(cur);
        dy += y(k) - _scene.y(cur);
        break;
      }
      final p = _scene.indexOf(_scene.parentId(cur));
      if (p <= 0 || p == cur) break;
      cur = p;
    }
    visualDx = dx;
    visualDy = dy;
  }

  /// Output of [resolveVisualOffset].
  double visualDx = 0, visualDy = 0;
}
