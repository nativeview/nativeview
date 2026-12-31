import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

final class _MapFocusTree implements OverlayFocusTree {
  _MapFocusTree({this.dead = 0, this.disabled = 0});

  final int dead;
  final int disabled;

  int _parent(int n) => switch (n) {
        11 || 20 || 30 => 10,
        21 => 20,
        31 => 30,
        41 => 40,
        _ => 0,
      };

  @override
  bool isLive(int node) => node != 0 && node != dead;

  @override
  bool isFocusable(int node) => isLive(node) && node != disabled;

  @override
  bool isWithin(int node, int ancestor) {
    var n = node;
    while (n != 0 && n != dead) {
      if (n == ancestor) {
        return true;
      }
      n = _parent(n);
    }
    return false;
  }
}

void runOverlayFocusRestore(Check c) {
  final m = OverlayFocusRestore();
  const modal = 1;
  const light = 0;

  OverlayFocusStep sync(List<(int, int)> ovs, int before, int after, {int dead = 0, int disabled = 0, (int, int) move = (0, 0)}) {
    final tree = _MapFocusTree(dead: dead, disabled: disabled);
    final ids = ovs.map((e) => e.$1).toList();
    var topmostModal = 0;
    var modalIdx = ovs.length;
    for (var i = ovs.length - 1; i >= 0; i--) {
      if (ovs[i].$2 == modal) {
        topmostModal = ovs[i].$1;
        modalIdx = i;
        break;
      }
    }
    bool inActive(int node) {
      if (modalIdx == ovs.length) {
        return true;
      }
      if (node == 0) {
        return false;
      }
      for (var i = modalIdx; i < ovs.length; i++) {
        if (tree.isWithin(node, ovs[i].$1)) {
          return true;
        }
      }
      return false;
    }

    m.updateIds(ids, before);
    return m.settleRaw(
      topmostModal: topmostModal,
      inActiveLayer: inActive,
      focused: after,
      tree: tree,
      movedTo: move.$1,
      moves: move.$2,
    );
  }

  const a = (10, modal), b = (20, modal), cc = (40, modal), pop = (30, light);

  // No modal: focus stays put; popover remembers its opener.
  c.eq(sync(const [], 5, 5), OverlayFocusStep.keep, 'no modal keep focused');
  c.eq(sync(const [], 0, 0), OverlayFocusStep.keep, 'no modal keep unfocused');
  c.eq(sync(const [pop], 5, 31), OverlayFocusStep.keep, 'popover open keep');
  c.eq(m.opener, 5, 'popover remembers opener');

  // Modal opens as popover closes: traps into modal, preserves opener.
  c.eq(sync(const [a], 5, 5), OverlayFocusStep.trap, 'modal replacing popover traps');
  c.eq(m.opener, 5, 'modal replacing popover preserves opener');
  c.eq(sync(const [a], 11, 11), OverlayFocusStep.keep, 'focus inside modal stays');

  // Popover inside modal: closing with focus inside restores opener in A.
  c.eq(sync(const [a, pop], 11, 31), OverlayFocusStep.keep, 'popover inside modal keep');
  c.eq(
    sync(const [a], 31, 31),
    const OverlayFocusStep(OverlayFocusAction.restore, 11),
    'closing popover inside modal restores opener',
  );

  // Nested modal B: traps, closing B restores opener in A, closing A restores 5.
  c.eq(sync(const [a, b], 11, 11), OverlayFocusStep.trap, 'nested modal B traps');
  c.eq(m.opener, 11, 'nested modal B records opener 11');
  c.eq(
    sync(const [a], 21, 21),
    const OverlayFocusStep(OverlayFocusAction.restore, 11),
    'closing B restores 11',
  );
  c.eq(
    sync(const [], 11, 0),
    const OverlayFocusStep(OverlayFocusAction.restore, 5),
    'closing A restores 5',
  );
  c.eq(m.opener, 0, 'opener cleared after all overlays close');

  // Removed opener blurs when no modal remains, or traps into remaining modal.
  c.eq(sync(const [a], 5, 11), OverlayFocusStep.keep, 'open A');
  c.eq(sync(const [], 11, 11, dead: 5), OverlayFocusStep.blur, 'dead opener blurs when no modal remains');
  m.clear();
  c.eq(sync(const [a], 5, 11), OverlayFocusStep.keep, 'reopen A');
  c.eq(sync(const [a, b], 11, 21), OverlayFocusStep.keep, 'open B');
  c.eq(sync(const [a], 21, 21, dead: 11), OverlayFocusStep.trap, 'dead opener traps into remaining modal');

  // Modal C replacing closed A inherits A's opener; closing both nested modals restores outer opener.
  m.clear();
  c.eq(sync(const [a], 5, 11), OverlayFocusStep.keep, 'open A for replace');
  c.eq(sync(const [cc], 11, 11), OverlayFocusStep.trap, 'replace A with C traps');
  c.eq(m.opener, 5, 'C inherits A opener');
  c.eq(
    sync(const [], 41, 41),
    const OverlayFocusStep(OverlayFocusAction.restore, 5),
    'closing C restores inherited opener 5',
  );
  c.eq(sync(const [a], 5, 11), OverlayFocusStep.keep, 'open A for double close');
  c.eq(sync(const [a, b], 11, 21), OverlayFocusStep.keep, 'open B for double close');
  c.eq(
    sync(const [], 21, 21),
    const OverlayFocusStep(OverlayFocusAction.restore, 5),
    'closing both nested modals restores outer opener 5',
  );

  // The host follows the engine: an element that asked first, then the opener of a closed overlay, then, without a usable focus, any other move.
  OverlayFocusStep to(int node) => OverlayFocusStep(OverlayFocusAction.restore, node);
  m.clear();
  c.eq(sync(const [], 5, 5, move: (1, 3)), to(1), 'an element asks for the focus');
  c.eq(sync(const [], 5, 5, move: (1, 3)), OverlayFocusStep.keep, 'once, not again with the next frame');
  c.eq(sync(const [], 0, 0, move: (5, 5)), to(5), 'nothing had the focus');
  c.eq(sync(const [], 5, 5, move: (5, 7)), OverlayFocusStep.keep, 'it has the focus already');
  c.eq(sync(const [], 5, 5, move: (0, 9)), OverlayFocusStep.keep, 'people moved the focus on');
  c.eq(sync(const [], 5, 5, move: (1, 9)), OverlayFocusStep.keep, 'that move is over');
  c.eq(sync(const [], 5, 5, dead: 5, move: (1, 12)), to(1), 'the next one after a removed element');
  c.eq(sync(const [], 5, 5, dead: 5, move: (0, 14)), OverlayFocusStep.blur, 'no next one');
  c.eq(sync(const [], 5, 5, move: (1, 16)), OverlayFocusStep.keep, 'a usable focus stays: the engine does not know every one');
  c.eq(sync(const [], 5, 5, move: (1, 19)), to(1), 'unless an element asks');
  c.eq(sync(const [], 5, 5, disabled: 5, move: (1, 22)), to(1), 'the next one after a disabled element');
  c.eq(sync(const [], 5, 5, disabled: 5, move: (0, 24)), OverlayFocusStep.keep, 'no next one: its own control knows what to do');
  c.eq(sync(const [], 5, 5, disabled: 1, move: (1, 27)), OverlayFocusStep.keep, 'one that is disabled gets none, even if it asks');
  m.clear();
  c.eq(sync(const [pop], 5, 31), OverlayFocusStep.keep, 'menu opened');
  c.eq(sync(const [], 31, 31, move: (1, 2)), to(5), 'the opener wins over a recovery');
  c.eq(sync(const [pop], 5, 31, move: (1, 2)), OverlayFocusStep.keep, 'menu opened again');
  c.eq(sync(const [], 31, 31, move: (1, 5)), to(1), 'an element that asks wins over the opener');
  c.eq(sync(const [pop], 5, 31, move: (0, 5)), OverlayFocusStep.keep, 'menu opened a third time');
  c.eq(sync(const [], 31, 31, disabled: 5, move: (1, 8)), to(1), 'the opener is disabled: the next one');
  c.eq(sync(const [pop], 5, 31, move: (0, 8)), OverlayFocusStep.keep, 'menu opened a fourth time');
  c.eq(sync(const [], 31, 31, disabled: 5, move: (0, 8)), OverlayFocusStep.blur, 'nothing keeps the focus without a next one');
  // One that closes and opens again before the settle is still the same: its opener is not an element inside of it.
  m.clear();
  c.eq(sync(const [a], 5, 11), OverlayFocusStep.keep, 'A opened');
  m.updateIds(const [], 11);
  c.eq(sync(const [a], 11, 11), OverlayFocusStep.keep, 'A closed and opened again');
  c.eq(m.opener, 5, 'and keeps its opener');
  c.eq(sync(const [], 11, 11), to(5), 'which gets the focus back');
  // The opener in the modal that stays is disabled: that modal takes the focus.
  c.eq(sync(const [a], 5, 11), OverlayFocusStep.keep, 'A opened again');
  c.eq(sync(const [a, b], 11, 21), OverlayFocusStep.keep, 'B opened in it');
  c.eq(sync(const [a], 21, 21, disabled: 11), OverlayFocusStep.trap, 'B closed, its opener is disabled');
  m.clear();
  c.eq(sync(const [a], 5, 5, move: (11, 2)), to(11), 'into the opened modal');
  c.eq(m.opener, 5, 'its opener is remembered');
  c.eq(sync(const [a], 11, 11, move: (5, 5)), OverlayFocusStep.keep, 'not out of the modal');
  m.clear();
  c.eq(sync(const [a], 5, 5, move: (0, 2)), OverlayFocusStep.trap, 'the modal takes the focus without a move');
  c.eq(sync(const [a], 0, 0, move: (0, 2)), OverlayFocusStep.keep, 'once: an unfocused window is left alone then');
  c.eq(sync(const [a], 0, 5, move: (0, 2)), OverlayFocusStep.trap, 'a focus outside of the modal is not');
  m.clear();
  c.eq(sync(const [], 5, 5, move: (1, 3)), to(1), 'a new surface counts again');
  // Programmatic blur (`nvFocusMovesBlur`) clears focus only when the host still focuses the requested node.
  c.eq(sync(const [], 5, 5, move: (5, 5 | nvFocusMovesBlur)), OverlayFocusStep.blur, 'programmatic blur matching node');
  c.eq(sync(const [], 5, 5, move: (5, 5 | nvFocusMovesBlur)), OverlayFocusStep.keep, 'programmatic blur fires once');
  c.eq(sync(const [], 5, 1, move: (5, 7 | nvFocusMovesBlur)), OverlayFocusStep.keep, 'programmatic blur ignores moved focus');
  c.eq(sync(const [], 0, 0, move: (5, 9 | nvFocusMovesBlur)), OverlayFocusStep.keep, 'programmatic blur ignores unfocused');
}
