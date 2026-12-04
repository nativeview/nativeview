import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';
import 'top_layer_vectors.generated.dart';

const Key64 _schema = Key64(0x54181C0E, 0x9CA6E2D1);

// Slots (generation 0): 1 root, 2 anchor button, 3 popover P, 4 modal M, 5 popover N nested in M,
// 6 manual toast T, 7 scroll container (scrolled y = 50), 8 anchor inside the scroller.
const int _p = 3, _m = 4, _n = 5, _t = 6;
const int _ld = nvOverlayFlagLightDismiss, _modal = nvOverlayFlagModal, _coe = nvOverlayFlagCloseOnEscape;

/// One overlay of a case: slot, flags, box, anchor slot.
typedef _Ov = (int slot, int flags, double x, double y, double w, double h, int anchor);

const _Ov _pop = (_p, _ld, 10, 40, 100, 100, 2);
const _Ov _mod = (_m, _modal | _coe, 100, 100, 200, 200, 0);
const _Ov _nested = (_n, _ld, 150, 150, 20, 20, 0);
const _Ov _toast = (_t, 0, 350, 0, 50, 50, 0);

/// The same scene as the Java `OverlaySlabTest` and the TS `overlay_slab.test.ts`.
/// Every fixture frame captures into one scratch, as a session's frames do (grow-only reuse).
final _treeScratch = TopLayerTreeScratch();

SceneReader _open(List<_Ov> ovs, {Uint8List? states, Uint32List? items}) {
  const cap = 9;
  final rows = Uint32List(cap * nodeRowWords);
  final rects = Float32List(cap * layoutRectFloats);
  void node(int i, int parent, double x, double y, double w, double h) {
    rows[i * nodeRowWords + 4] = parent;
    rows[i * nodeRowWords + 7] = 0xFF << 8 | 1 << 24; // generation 0, no primary table, LIVE
    rects.setAll(i * layoutRectFloats, [x, y, w, h]);
  }

  node(1, 0, 0, 0, 400, 400);
  node(2, 1, 10, 10, 50, 20);
  node(3, 1, 0, 0, 100, 100);
  node(4, 1, 0, 0, 200, 200);
  node(5, 4, 50, 50, 20, 20);
  node(6, 1, 0, 0, 50, 50);
  node(7, 1, 0, 300, 100, 100);
  node(8, 7, 0, 320, 10, 10);
  final scroll = Uint32List(3);
  Float32List.sublistView(scroll)[2] = 50;
  scroll[0] = 7;
  final words = items ?? Uint32List(ovs.length * overlayItemWords);
  final itemsF = Float32List.sublistView(words);
  final tl = states ?? Uint8List(cap);
  for (var k = 0; k < ovs.length; k++) {
    final (slot, flags, x, y, w, h, anchor) = ovs[k];
    final b = k * overlayItemWords;
    words[b] = slot;
    itemsF.setAll(b + 1, [x, y, w, h]);
    words[b + 5] = flags;
    words[b + 6] = 0x8C2A170F;
    words[b + 7] = anchor;
    if (states == null) tl[slot] = nvTopLayerStateHoisted;
  }
  return SceneReader(
    expectedSchema: _schema,
    schemaHash: _schema,
    frameId: const Key64(1, 0),
    nodeCapacity: cap,
    rows: rows,
    rects: rects,
    textSlab: Uint8List(0),
    childrenSlab: Uint32List(0),
    dirtyIndices: Uint32List(0),
    removedIds: Uint32List(0),
    scrollOffsets: scroll,
    overlays: words,
    treeScratch: _treeScratch,
    // The runtime publishes the topmost MODAL-flagged overlay as the `topmost_modal` fact.
    facts: sceneFactEntries(
        topLayerStates: tl,
        boxKinds: Uint8List(tl.length),
        topmostModal: ovs.lastWhere((o) => o.$2 & _modal != 0, orElse: () => (0, 0, 0, 0, 0, 0, 0)).$1),
  );
}

/// Parent-map tree of one generated vector.
final class _VectorTree implements TopLayerTree {
  _VectorTree(this.parents);

  final Map<int, int> parents;

  @override
  bool isWithin(int node, int ancestor) {
    var cur = node;
    for (var hops = 0; cur != 0 && hops <= parents.length; hops++) {
      if (cur == ancestor) return true;
      cur = parents[cur] ?? 0;
    }
    return false;
  }
}

/// Every generated conformance vector ([INV:top-layer-policy-conformance]): the verdicts the Rust
/// reference computed, plus the close-key probes.
void _vectors(Check c) {
  c.that(topLayerPressVectors.length >= 40, 'conformance vector count');
  for (final v in topLayerPressVectors) {
    final words = Uint32List(v.overlays.length * overlayItemWords);
    final f = Float32List.sublistView(words);
    for (var k = 0; k < v.overlays.length; k++) {
      final o = v.overlays[k];
      final b = k * overlayItemWords;
      words[b] = o.node;
      f.setAll(b + 1, [o.x, o.y, o.width, o.height]);
      words[b + 5] = o.flags | o.layer << 16;
      words[b + 6] = o.color;
      words[b + 7] = o.anchor;
    }
    final dismissed = <int>[];
    final got = topLayerPress(words, v.topmostModal, v.x, v.y, v.hit, _VectorTree(topLayerTrees[v.tree]), dismissed.add);
    c.eq(got, (outcome: v.outcome, target: v.until, modalBarrier: v.modalBarrier), v.name);
    c.eq(dismissed.join(','), v.dismissed.join(','), '${v.name} dismissed');
  }
  for (final (key, isClose) in closeKeyVectors) {
    c.eq(isCloseRequestKey(key), isClose, "close key '$key'");
  }
}

void runOverlaySlab(Check c) {
  _vectors(c);

  final o = _open([_pop, _mod, _toast]).overlays;
  c.eq(o.find(_t), 2, 'find');
  c.eq(o.find(0), -1, 'find null');
  c.eq(o.backdropArgb(0), 0x8C0F172A, 'RGBA8888 -> ARGB');

  // The slab is a snapshot: clobbering the frame's overlay memory changes nothing.
  final frame = Uint32List(2 * overlayItemWords);
  final snap = _open([_mod, _nested], items: frame).overlays;
  frame.fillRange(0, frame.length, 0xFFFFFFFF);
  c.eq(snap.nodeId(0), _m, 'items were copied');
  c.that(snap.isWithin(_n, _m) && snap.isWithin(_m, _m) && !snap.isWithin(_m, _n) && !snap.isWithin(2, _m), 'tree');
  c.that(!snap.isWithin(_n | 1 << 24, _m) && !snap.isWithin(99, 1), 'stale or out of range');
  final closed = <int>[];
  c.eq(snap.pressOutcome(5, 5, 2, closed.add), (outcome: OverlayPress.lightDismiss, target: _n, modalBarrier: true),
      'press survives the frame');
  c.eq(closed.join(','), '$_n', 'the popover above the modal closes, the modal blocks');
  c.eq(snap.pressOutcome(155, 155, _n).outcome, OverlayPress.inside, 'hit by tree');

  final hidden = _open([(_m, _modal, 0, 0, 1, 1, 0)],
      states: Uint8List(9)..[_m] = nvTopLayerStateHoisted..[_p] = nvTopLayerStateHidden).overlays;
  c.eq(hidden.topLayerState(_m), nvTopLayerStateHoisted, 'hoisted');
  c.eq(hidden.topLayerState(_p), nvTopLayerStateHidden, 'hidden');
  c.eq(hidden.topLayerState(2), nvTopLayerStateNone, 'none');
  final e = c.throwsA<SceneException>(() => _open([_pop, (_p, 0, 0, 0, 1, 1, 0)]), 'duplicate overlay node');
  c.eq(e?.kind, SceneErrorKind.invalidOverlay, 'duplicate kind');
}
