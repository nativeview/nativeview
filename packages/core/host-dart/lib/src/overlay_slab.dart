/// The frame's top-layer overlays (`NveSceneView::overlays`, back to front) and
/// `top_layer_states`, validated once, plus the one host-side overlay policy every Dart / Flutter
/// host shares: topmost modal, the close-request target, and the pointer-press outcome (light
/// dismiss with anchor exclusion, modal barrier) of the Skia shell reference. Every read is
/// allocation-free: items are read by index, never decoded into objects.
///
/// The items and the derived press policy (each overlay's enclosing open overlay, its anchor's
/// viewport box) are copied at construction, so [OverlaySlab.pressOutcome],
/// [OverlaySlab.topmostModal], and [OverlaySlab.topmostCloseRequestTarget] stay valid after the
/// zero-copy frame is released (`RuntimeSession.withScene`). [OverlaySlab.topLayerState],
/// [OverlaySlab.topLayerRootOf], and [OverlaySlab.resolveVisualOffset] read the frame and are valid
/// only while it is.
library;

import 'dart:typed_data';

import 'generated/nve_abi_const.generated.dart'
    show
        nveOverlayFlagBackdropScrim,
        nveOverlayFlagCloseOnEscape,
        nveOverlayFlagLightDismiss,
        nveOverlayFlagMask,
        nveOverlayFlagModal,
        nveOverlayItemSize,
        nveOverlayLayerMax,
        nveTopLayerStateHidden,
        nveTopLayerStateHoisted,
        nveTopLayerStateNone;
import 'scene_reader.dart' show SceneErrorKind, SceneException, SceneReader;

/// `u32` words per `NveOverlayItem`.
const int overlayItemWords = nveOverlayItemSize ~/ 4;

// Word layout of `NveOverlayItem`: node_id, x, y, width, height, flags | layer << 16 | pad << 24,
// backdrop_color, anchor_node_id.
const int _wNode = 0, _wX = 1, _wY = 2, _wW = 3, _wH = 4, _wBits = 5, _wColor = 6, _wAnchor = 7;

/// Outcome of [OverlaySlab.pressOutcome].
enum OverlayPress {
  /// No open overlay reacts; the press reaches the scene.
  none,

  /// The press lands inside overlay [OverlaySlab.pressTarget].
  inside,

  /// Send `close` to overlay [OverlaySlab.pressTarget].
  lightDismiss,

  /// Modal [OverlaySlab.pressTarget] blocks the press (no close).
  blockedByModal,
}

final class OverlaySlab {
  /// Validates [overlays] (whole `NveOverlayItem` words) and [topLayerStates] (`>= nodeCapacity`
  /// bytes) against [scene]'s rows; throws [SceneException] on the first invalid entry.
  OverlaySlab(this._scene, Uint32List overlays, Uint8List topLayerStates)
      : _items = overlays.isEmpty ? overlays : Uint32List.fromList(overlays),
        _states = topLayerStates {
    if (overlays.length % overlayItemWords != 0) {
      throw SceneException(
          SceneErrorKind.missingSlab, 'overlays has ${overlays.length} words, not a multiple of $overlayItemWords');
    }
    final cap = _scene.nodeCapacity;
    if (topLayerStates.length < cap) {
      throw SceneException(SceneErrorKind.missingSlab, 'topLayerStates has ${topLayerStates.length} bytes < nodeCapacity $cap');
    }
    for (var i = 0; i < cap; i++) {
      if (topLayerStates[i] > nveTopLayerStateHidden) {
        throw SceneException(SceneErrorKind.invalidTopLayerState, 'topLayerStates[$i] = ${topLayerStates[i]}');
      }
    }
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
    _derive();
  }

  final SceneReader _scene;
  final Uint32List _items;
  late final Float32List _itemsF = Float32List.sublistView(_items);
  final Uint8List _states;
  int _pressTarget = 0;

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

  /// Takes close requests (hosts forward `Escape` / Back as a key; the runtime closes).
  bool closeOnEscape(int i) => flags(i) & nveOverlayFlagCloseOnEscape != 0;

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

  /// The open top-layer root whose subtree holds [nodeId] (itself when it is one), or `0`: the
  /// `hitRoot` of [pressOutcome] for a host that hit-tests the scene. O(depth).
  int topLayerRootOf(int nodeId) {
    var cur = nodeId;
    for (var depth = 0; cur != 0 && depth < _scene.nodeCapacity; depth++) {
      final index = _scene.indexOf(cur);
      if (index <= 0) return 0;
      if (_states[index] == nveTopLayerStateHoisted) return cur;
      cur = _scene.parentId(index);
    }
    return 0;
  }

  /// Index of the topmost modal overlay, or `-1`: everything beneath it is inert.
  int topmostModal() {
    for (var i = count - 1; i >= 0; i--) {
      if (isModal(i)) return i;
    }
    return -1;
  }

  /// The overlay the runtime closes on an unconsumed `Escape` / Back: front to back, the first
  /// modal or close-on-escape overlay owns the request and closes only if close-on-escape
  /// (`LaidOutScene::close_request_target`). A host that must answer "did you consume Back?"
  /// synchronously (Flutter `PopScope.canPop`) consumes iff this is non-zero, and forwards the key
  /// either way.
  int topmostCloseRequestTarget() {
    for (var i = count - 1; i >= 0; i--) {
      final f = flags(i);
      if (f & (nveOverlayFlagModal | nveOverlayFlagCloseOnEscape) != 0) {
        return f & nveOverlayFlagCloseOnEscape != 0 ? nodeId(i) : 0;
      }
    }
    return 0;
  }

  /// Outcome of a primary pointer DOWN at viewport `(x, y)`; [hitRoot] is the open top-layer root
  /// whose subtree the host's hit test landed in (`0`: none or unknown, e.g. a scrim was hit; see
  /// [topLayerRootOf]). Front to back: inside an overlay (the hit is in its subtree, nested open
  /// overlays included, or its box contains the point) ends the walk; a modal closes when
  /// light-dismissable and otherwise blocks; a light-dismiss overlay closes unless the point is on
  /// its anchor's viewport box; manual overlays let the press through. [pressTarget] names the
  /// overlay of a non-[OverlayPress.none] outcome.
  OverlayPress pressOutcome(double x, double y, int hitRoot) {
    final hit = find(hitRoot);
    for (var i = count - 1; i >= 0; i--) {
      _pressTarget = nodeId(i);
      if (_encloses(i, hit) || _contains(this.x(i), this.y(i), width(i), height(i), x, y)) return OverlayPress.inside;
      final f = flags(i);
      final dismiss = f & nveOverlayFlagLightDismiss != 0;
      if (f & nveOverlayFlagModal != 0) return dismiss ? OverlayPress.lightDismiss : OverlayPress.blockedByModal;
      if (dismiss) {
        final a = 4 * i;
        if (!_contains(_anchorBox[a], _anchorBox[a + 1], _anchorBox[a + 2], _anchorBox[a + 3], x, y)) {
          return OverlayPress.lightDismiss;
        }
        break;
      }
    }
    _pressTarget = 0;
    return OverlayPress.none;
  }

  /// Overlay node id of the last [pressOutcome] (`0` for [OverlayPress.none]).
  int get pressTarget => _pressTarget;

  /// Index of the open overlay enclosing overlay `i`, or `-1`; and each overlay's anchor viewport
  /// box `(x, y, w, h)` (`w < 0`: unanchored). Derived once at construction.
  late final Int32List _parentOverlay = Int32List(count);
  late final Float32List _anchorBox = Float32List(4 * count);

  void _derive() {
    for (var i = 0; i < count; i++) {
      final parent = _scene.parentId(_scene.indexOf(nodeId(i)));
      _parentOverlay[i] = parent == 0 ? -1 : find(topLayerRootOf(parent));
      _anchorBox[4 * i + 2] = -1;
      final anchor = _scene.indexOf(anchorNodeId(i));
      if (anchor > 0) {
        resolveVisualOffset(anchor);
        _anchorBox
          ..[4 * i] = _scene.x(anchor) + visualDx
          ..[4 * i + 1] = _scene.y(anchor) + visualDy
          ..[4 * i + 2] = _scene.width(anchor) < 0 ? 0 : _scene.width(anchor)
          ..[4 * i + 3] = _scene.height(anchor) < 0 ? 0 : _scene.height(anchor);
      }
    }
  }

  /// Overlay [outer] is overlay [inner] or encloses it through nested open overlays.
  bool _encloses(int outer, int inner) {
    for (var k = inner, depth = 0; k >= 0 && depth <= count; depth++) {
      if (k == outer) return true;
      k = _parentOverlay[k];
    }
    return false;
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

  static bool _contains(double rx, double ry, double rw, double rh, double x, double y) =>
      rw >= 0 && x >= rx && y >= ry && x < rx + rw && y < ry + rh;
}
