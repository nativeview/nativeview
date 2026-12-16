/// The frame's top-layer overlays (`NvSceneView::overlays`, back to front) and their
/// `top_layer_states` scene fact, validated once. The topmost modal and the close-request target
/// are runtime scene facts ([SceneReader.facts]), and top-layer press / light-dismiss runs in the
/// core pointer resolver (`push_pointer_raw`). Items are read by index, never decoded into objects.
library;

import 'dart:typed_data';

import '../generated/nv_abi_const.generated.dart'
    show
        nvOverlayFlagBackdropScrim,
        nvOverlayFlagLightDismiss,
        nvOverlayFlagMask,
        nvOverlayFlagModal,
        nvOverlayItemSize,
        nvOverlayLayerMax,
        nvOverlayPlacementMax,
        nvTopLayerStateHoisted,
        nvTopLayerStateNone;
import 'reader.dart' show SceneErrorKind, SceneException, SceneReader;

/// `u32` words per `NvOverlayItem`.
const int overlayItemWords = nvOverlayItemSize ~/ 4;

// Word layout of `NvOverlayItem`: node_id, x, y, width, height, flags | layer << 16 | pad << 24,
// backdrop_color, anchor_node_id.
const int _wNode = 0, _wX = 1, _wY = 2, _wW = 3, _wH = 4, _wBits = 5, _wColor = 6, _wAnchor = 7;

final class OverlaySlab {
  /// Validates [overlays] (whole `NvOverlayItem` words) against [scene]'s rows and its
  /// `top_layer_states` scene fact (already validated by `SceneFacts.resolve`); throws
  /// [SceneException] on the first invalid entry.
  OverlaySlab(this._scene, Uint32List overlays, Uint8List topLayerStates)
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
      if (((bits >>> 16) & 0xFF) > nvOverlayLayerMax || (bits >>> 24) > nvOverlayPlacementMax || (bits & 0xFFFF & ~nvOverlayFlagMask) != 0) {
        _invalid(i, 'invalid flags/layer/placement');
      }
      if (topLayerStates[index] != nvTopLayerStateHoisted) {
        throw SceneException(SceneErrorKind.invalidTopLayerState, 'overlay $i node $nid not hoisted');
      }
    }
  }

  final SceneReader _scene;
  final Uint32List _items;
  late final Float32List _itemsF = Float32List.sublistView(_items);
  final Uint8List _states;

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

  /// `NV_OVERLAY_FLAG_*` bits.
  int flags(int i) => _items[_at(i) + _wBits] & 0xFFFF;

  /// `NV_OVERLAY_LAYER_*`.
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

  bool isModal(int i) => flags(i) & nvOverlayFlagModal != 0;
  bool hasBackdropScrim(int i) => flags(i) & nvOverlayFlagBackdropScrim != 0;
  bool lightDismiss(int i) => flags(i) & nvOverlayFlagLightDismiss != 0;

  int _at(int i) {
    if (i < 0 || i >= count) throw RangeError('overlay $i outside $count');
    return i * overlayItemWords;
  }

  // ---- queries -----------------------------------------------------------------------------

  /// Index of open overlay [nodeId], or `-1`.
  int find(int nodeId) {
    if (nodeId == 0) return -1;
    final n = count;
    for (var i = 0; i < n; i++) {
      if (_items[i * overlayItemWords + _wNode] == nodeId) return i;
    }
    return -1;
  }

  /// Whether live [node] is [ancestor] or a scene descendant of it (generation-checked, bounded).
  bool isWithin(int node, int ancestor) {
    if (node == 0 || ancestor == 0) return false;
    var id = node;
    final cap = _scene.nodeCapacity;
    for (var hops = 0; id != 0 && hops <= cap; hops++) {
      final idx = _scene.indexOf(id);
      if (idx <= 0) return false;
      if (id == ancestor) return true;
      if (idx == 1) return false;
      id = _scene.parentId(idx);
    }
    return false;
  }

  /// Paint index of the published `topmost_modal` overlay, or [count] when none is open.
  int get topmostModalIndex {
    final modal = _scene.facts.topmostModal;
    if (modal == 0) return count;
    for (var i = count - 1; i >= 0; i--) {
      if (_items[i * overlayItemWords + _wNode] == modal) return i;
    }
    return count;
  }

  /// Whether [node] takes focus and input: everything without a modal, else only the topmost modal
  /// and overlays painted above it (matching `nv::host::TopLayerPolicy::in_active_layer`).
  bool inActiveLayer(int node) {
    final modal = topmostModalIndex;
    if (modal == count) return true;
    if (node == 0) return false;
    for (var i = modal; i < count; i++) {
      if (isWithin(node, _items[i * overlayItemWords + _wNode])) return true;
    }
    return false;
  }

  /// O(1) `NV_TOP_LAYER_STATE_*` of packed [nodeId]: `HOISTED` for an open top-layer root,
  /// `HIDDEN` for a closed overlay root (its subtree stays alive but hidden), `NONE` otherwise and
  /// for stale or out-of-range ids. Hosts never walk ancestors.
  int topLayerState(int nodeId) {
    final index = _scene.indexOf(nodeId);
    return index <= 0 ? nvTopLayerStateNone : _states[index];
  }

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
      final k = _states[cur] == nvTopLayerStateHoisted ? find(_scene.nodeId(cur)) : -1;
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

  /// Top-layer press outcome at viewport `(px, py)` over native press hit [pressHit] (`0`: none);
  /// invokes [dismiss] front-to-back for every light-dismissed overlay (mirrors Swift
  /// `TopLayerPolicy.pressOutcome` and Java `OverlaySlab.pressOutcome`).
  ({OverlayPressKind kind, int target, bool modalBarrier}) pressOutcome(
    double px,
    double py,
    int pressHit, {
    void Function(int nodeId)? dismiss,
  }) {
    bool contains(int i) {
      final ox = x(i), oy = y(i);
      return px >= ox && px < ox + width(i) && py >= oy && py < oy + height(i);
    }

    bool within(int ancestor) => ancestor != 0 && pressHit != 0 && isWithin(pressHit, ancestor);

    final modal = topmostModalIndex;
    var from = count;
    var barrier = false;
    var inside = false;
    for (var i = count - 1; i >= 0; i--) {
      final contained = within(nodeId(i)) || contains(i);
      if (i != modal && !lightDismiss(i)) {
        inside = inside || contained;
        continue;
      }
      if (contained) {
        inside = true;
        break;
      }
      if (i == modal) {
        barrier = !inside;
        if (lightDismiss(i)) from = i;
        break;
      }
      if (within(anchorNodeId(i)) && inActiveLayer(pressHit)) {
        inside = true;
        break;
      }
      from = i;
    }
    if (from >= count) {
      return (
        kind: barrier
            ? OverlayPressKind.blockedByModal
            : (inside ? OverlayPressKind.inside : OverlayPressKind.none),
        target: 0,
        modalBarrier: barrier,
      );
    }
    if (dismiss != null) {
      for (var i = count - 1; i >= from; i--) {
        if (lightDismiss(i)) dismiss(nodeId(i));
      }
    }
    return (kind: OverlayPressKind.lightDismiss, target: nodeId(from), modalBarrier: barrier);
  }
}

/// Classification of a primary press against open top-layer overlays.
enum OverlayPressKind { none, inside, blockedByModal, lightDismiss }
