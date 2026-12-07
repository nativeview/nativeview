import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

final class _MapFocusTree implements OverlayFocusTree {
  _MapFocusTree({this.dead = 0});

  final int dead;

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
  bool isWithin(int node, int ancestor) {
    var n = node;
    while (n != 0 && n != dead) {
      if (n == ancestor) return true;
      n = _parent(n);
    }
    return false;
  }
}

void main() {
  test('OverlayFocusRestore matches C++ reference semantics', () {
    final m = OverlayFocusRestore();
    const modal = 1;
    const light = 0;

    OverlayFocusStep sync(List<(int, int)> ovs, int before, int after, {int dead = 0}) {
      final tree = _MapFocusTree(dead: dead);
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
        if (modalIdx == ovs.length) return true;
        if (node == 0) return false;
        for (var i = modalIdx; i < ovs.length; i++) {
          if (tree.isWithin(node, ovs[i].$1)) return true;
        }
        return false;
      }

      m.updateIds(ids, before);
      return m.settleRaw(topmostModal: topmostModal, inActiveLayer: inActive, focused: after, tree: tree);
    }

    const a = (10, modal), b = (20, modal), c = (40, modal), pop = (30, light);

    // No modal: focus stays put; popover remembers its opener.
    expect(sync(const [], 5, 5), OverlayFocusStep.keep);
    expect(sync(const [], 0, 0), OverlayFocusStep.keep);
    expect(sync(const [pop], 5, 31), OverlayFocusStep.keep);
    expect(m.opener, 5);

    // Modal opens as popover closes: traps into modal, preserves opener.
    expect(sync(const [a], 5, 5), OverlayFocusStep.trap);
    expect(m.opener, 5);
    expect(sync(const [a], 11, 11), OverlayFocusStep.keep);

    // Popover inside modal: closing with focus inside restores opener in A.
    expect(sync(const [a, pop], 11, 31), OverlayFocusStep.keep);
    expect(sync(const [a], 31, 31), const OverlayFocusStep(OverlayFocusAction.restore, 11));

    // Nested modal B: traps, closing B restores opener in A, closing A restores 5.
    expect(sync(const [a, b], 11, 11), OverlayFocusStep.trap);
    expect(m.opener, 11);
    expect(sync(const [a], 21, 21), const OverlayFocusStep(OverlayFocusAction.restore, 11));
    expect(sync(const [], 11, 0), const OverlayFocusStep(OverlayFocusAction.restore, 5));
    expect(m.opener, 0);

    // Removed opener blurs when no modal remains, or traps into remaining modal.
    expect(sync(const [a], 5, 11), OverlayFocusStep.keep);
    expect(sync(const [], 11, 11, dead: 5), OverlayFocusStep.blur);
    m.clear();
    expect(sync(const [a], 5, 11), OverlayFocusStep.keep);
    expect(sync(const [a, b], 11, 21), OverlayFocusStep.keep);
    expect(sync(const [a], 21, 21, dead: 11), OverlayFocusStep.trap);

    // Modal C replacing closed A inherits A's opener; closing both nested modals restores outer opener.
    m.clear();
    expect(sync(const [a], 5, 11), OverlayFocusStep.keep);
    expect(sync(const [c], 11, 11), OverlayFocusStep.trap);
    expect(m.opener, 5);
    expect(sync(const [], 41, 41), const OverlayFocusStep(OverlayFocusAction.restore, 5));
    expect(sync(const [a], 5, 11), OverlayFocusStep.keep);
    expect(sync(const [a, b], 11, 21), OverlayFocusStep.keep);
    expect(sync(const [], 21, 21), const OverlayFocusStep(OverlayFocusAction.restore, 5));
  });
}
