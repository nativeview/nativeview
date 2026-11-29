import 'dart:typed_data';

import 'package:nve_host/nve_host.dart';

import 'check.dart';

const Key64 _schema = Key64(0x54181C0E, 0x9CA6E2D1);

// Slots (generation 0): 1 root, 2 anchor button, 3 popover P, 4 modal M, 5 popover N nested in M,
// 6 manual toast T, 7 scroll container (scrolled y = 50), 8 anchor inside the scroller.
const int _p = 3, _m = 4, _n = 5, _t = 6;
const int _ld = nveOverlayFlagLightDismiss, _modal = nveOverlayFlagModal, _coe = nveOverlayFlagCloseOnEscape;

/// One overlay of a case: slot, flags, box, anchor slot.
typedef _Ov = (int slot, int flags, double x, double y, double w, double h, int anchor);

const _Ov _pop = (_p, _ld, 10, 40, 100, 100, 2);
const _Ov _mod = (_m, _modal | _coe, 100, 100, 200, 200, 0);
const _Ov _modLd = (_m, _modal | _ld, 100, 100, 200, 200, 0);
const _Ov _nested = (_n, _ld, 150, 150, 20, 20, 0);
const _Ov _toast = (_t, 0, 350, 0, 50, 50, 0);
const _Ov _scrolledAnchor = (_p, _ld, 200, 0, 50, 50, 8);

/// The same scene as the Java `OverlaySlabTest` and the TS `overlay_slab.test.ts`.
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
    if (states == null) tl[slot] = nveTopLayerStateHoisted;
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
    facts: sceneFactEntries(topLayerStates: tl),
  );
}

void runOverlaySlab(Check c) {
  // (name, overlays, x, y, hit root, outcome, target)
  final cases = <(String, List<_Ov>, double, double, int, OverlayPress, int)>[
    ('no overlays', [], 5, 5, 0, OverlayPress.none, 0),
    ('inside the popover box', [_pop], 20, 50, 0, OverlayPress.inside, _p),
    ('outside closes the popover', [_pop], 300, 380, 0, OverlayPress.lightDismiss, _p),
    ('the anchor never light-dismisses', [_pop], 20, 15, 0, OverlayPress.none, 0),
    ('hit in the subtree beyond the box', [_pop], 300, 380, _p, OverlayPress.inside, _p),
    ('modal blocks without light dismiss', [_mod], 5, 5, 0, OverlayPress.blockedByModal, _m),
    ('light-dismiss modal closes', [_modLd], 5, 5, 0, OverlayPress.lightDismiss, _m),
    ('inside the modal', [_mod], 150, 120, _m, OverlayPress.inside, _m),
    ('modal body closes its nested popover', [_mod, _nested], 120, 120, _m, OverlayPress.lightDismiss, _n),
    ('nested popover hit', [_mod, _nested], 155, 155, _n, OverlayPress.inside, _n),
    ('a nested hit is inside the enclosing modal', [_nested, _mod], 5, 5, _n, OverlayPress.inside, _m),
    ('manual toast is skipped', [_pop, _toast], 300, 380, 0, OverlayPress.lightDismiss, _p),
    ('inside the manual toast', [_pop, _toast], 360, 10, _t, OverlayPress.inside, _t),
    ('popover above the modal closes first', [_mod, _pop], 5, 390, 0, OverlayPress.lightDismiss, _p),
    ('scrolled anchor at its viewport box', [_scrolledAnchor], 5, 275, 0, OverlayPress.none, 0),
    ("scrolled anchor's unscrolled box closes", [_scrolledAnchor], 5, 325, 0, OverlayPress.lightDismiss, _p),
  ];
  for (final (name, ovs, x, y, hit, outcome, target) in cases) {
    final o = _open(ovs).overlays;
    c.eq(o.pressOutcome(x, y, hit), outcome, name);
    c.eq(o.pressTarget, target, '$name target');
  }

  final close = <(String, List<_Ov>, int)>[
    ('none open', [], 0),
    ('light dismiss alone takes no close request', [_pop], 0),
    ('close-on-escape popover', [(_p, _ld | _coe, 0, 0, 1, 1, 0)], _p),
    ('front close-on-escape wins', [(_m, _modal, 0, 0, 1, 1, 0), (_p, _coe, 0, 0, 1, 1, 0)], _p),
    ('a non-escapable modal owns and blocks', [(_p, _coe, 0, 0, 1, 1, 0), (_m, _modal, 0, 0, 1, 1, 0)], 0),
    ('escapable modal', [_mod], _m),
  ];
  for (final (name, ovs, want) in close) {
    c.eq(_open(ovs).overlays.topmostCloseRequestTarget(), want, name);
  }
  final o = _open([_pop, _mod, _toast]).overlays;
  c.eq(o.topmostModal(), 1, 'topmost modal index');
  c.eq(_open([_pop, _toast]).overlays.topmostModal(), -1, 'no modal');
  c.eq(o.find(_t), 2, 'find');
  c.eq(o.find(0), -1, 'find null');
  c.eq(o.backdropArgb(0), 0x8C0F172A, 'RGBA8888 -> ARGB');
  c.eq(o.topLayerRootOf(5), _m, "a nested node's root is the modal");
  c.eq(_open([_pop]).overlays.topLayerRootOf(8), 0, 'not in the top layer');

  // The slab is a snapshot: clobbering the frame's overlay memory changes nothing.
  final frame = Uint32List(overlayItemWords);
  final snap = _open([_mod], items: frame).overlays;
  frame.fillRange(0, frame.length, 0xFFFFFFFF);
  c.eq(snap.nodeId(0), _m, 'items were copied');
  c.eq(snap.pressOutcome(5, 5, 0), OverlayPress.blockedByModal, 'press survives the frame');
  c.eq(snap.topmostCloseRequestTarget(), _m, 'close target survives the frame');

  final hidden = _open([(_m, _modal, 0, 0, 1, 1, 0)],
      states: Uint8List(9)..[_m] = nveTopLayerStateHoisted..[_p] = nveTopLayerStateHidden).overlays;
  c.eq(hidden.topLayerState(_m), nveTopLayerStateHoisted, 'hoisted');
  c.eq(hidden.topLayerState(_p), nveTopLayerStateHidden, 'hidden');
  c.eq(hidden.topLayerState(2), nveTopLayerStateNone, 'none');
  final e = c.throwsA<SceneException>(() => _open([_pop, (_p, 0, 0, 0, 1, 1, 0)]), 'duplicate overlay node');
  c.eq(e?.kind, SceneErrorKind.invalidOverlay, 'duplicate kind');
}
