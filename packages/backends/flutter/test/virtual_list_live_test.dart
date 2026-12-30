// Live `libnv_runtime` + Kitchen Sink `nativeview-virtual-list` verification through Flutter's
// `NvCanvasController` / `NvCanvasView`: verifies 2-pass `on_layout` auto-measurement,
// `FlowSpacers` visual scroll offsets (`Jump #500`, `Prepend +3`, `Streaming Chat`, `Recycled 100k`),
// `Horizontal` carousel, `Masonry`, and `Slivers + Sticky` all render visible rows inside their
// scroll viewports.
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

int _nowUs(WidgetTester tester) => tester.binding.currentSystemFrameTimeStamp.inMicroseconds;

/// Finds the first live, non-hidden node whose text equals or contains [needle].
int _findTextNode(NvSceneTree t, String needle, {bool exact = false}) {
  final textTable = t.s.findTable(TextTable.key);
  if (textTable == null) return 0;
  for (var i = 1; i < t.s.nodeCapacity; i++) {
    if (!t.s.isLive(i) || t.isDisplayNone(i)) continue;
    final row = t.s.rowOf(textTable, i);
    if (row < 0) continue;
    final text = t.s.str(textTable, row, TextTable.text);
    if (exact ? text == needle : text.contains(needle)) {
      return i;
    }
  }
  return 0;
}

/// Finds the nearest interactive ancestor (or self) of [nodeSlot].
int _pressableAncestor(NvSceneTree t, int nodeSlot) {
  var cur = nodeSlot;
  while (cur > 0) {
    if (t.eventMask(cur) & NvInteractionEventSet.press != 0) return cur;
    final pId = t.s.parentId(cur);
    if (pId == 0) break;
    cur = t.s.indexOf(pId);
  }
  return nodeSlot;
}

/// Finds the nearest scroll container ancestor of [nodeSlot].
int _scrollAncestor(NvSceneTree t, int nodeSlot) {
  var cur = nodeSlot;
  while (cur > 0) {
    final pId = t.s.parentId(cur);
    if (pId == 0) break;
    cur = t.s.indexOf(pId);
    if (cur > 0 && t.isScrollContainer(cur)) return cur;
  }
  return 0;
}

/// Dispatches a press directly on the button matching [label] (even if below the viewport).
Future<void> _pressButtonByLabel(WidgetTester tester, NvCanvasController c, String label) async {
  final nodeId = c.withTree((t) {
    final slot = _findTextNode(t, label, exact: true);
    expect(slot, isNot(0), reason: 'button label "$label" must exist in live scene');
    return t.s.nodeId(_pressableAncestor(t, slot));
  });
  c.dispatch([RuntimeEvent.press(nodeId, 1.0, 1.0, timestampUs: _nowUs(tester))]);
  await settle(tester, c);
}

/// Asserts that a node matching [needle] exists and its visual rect (after scroll shifts)
/// intersects its enclosing scroll container's visual rect.
void _expectRowVisibleInScroller(NvCanvasController c, String needle) {
  final (found, rowRect, scrollerRect, shift) = c.withTree((t) {
    final slot = _findTextNode(t, needle);
    if (slot == 0) return (false, Rect.zero, Rect.zero, Offset.zero);
    final scroller = _scrollAncestor(t, slot);
    expect(scroller, isNot(0), reason: '"$needle" must sit inside a scroll container');
    return (true, t.visualRect(slot), t.visualRect(scroller), t.scrollShift(scroller));
  });
  expect(found, isTrue, reason: 'expected row containing "$needle" to be mounted');
  expect(
    rowRect.overlaps(scrollerRect),
    isTrue,
    reason: 'row "$needle" ($rowRect) must be visible inside its scroll container ($scrollerRect, shift=$shift)',
  );
}

/// Counts live non-hidden text nodes matching [prefix] inside [scrollerSlot]: both rows intersecting
/// the viewport and lookahead rows mounted strictly below the viewport, plus the highest row index.
({int visible, int belowViewport, int maxRowIndex}) _rowStatsInScroller(
  NvSceneTree t,
  int scrollerSlot,
  String prefix,
) {
  final textTable = t.s.findTable(TextTable.key);
  if (textTable == null || scrollerSlot <= 0) {
    return (visible: 0, belowViewport: 0, maxRowIndex: -1);
  }
  final scrollerRect = t.visualRect(scrollerSlot);
  var visible = 0;
  var belowViewport = 0;
  var maxRowIndex = -1;
  final re = RegExp(r'Row #(\d+)');
  for (var i = 1; i < t.s.nodeCapacity; i++) {
    if (!t.s.isLive(i) || t.isDisplayNone(i)) continue;
    final row = t.s.rowOf(textTable, i);
    if (row < 0) continue;
    final text = t.s.str(textTable, row, TextTable.text);
    if (!text.contains(prefix)) continue;
    if (_scrollAncestor(t, i) != scrollerSlot) continue;
    final r = t.visualRect(i);
    if (r.overlaps(scrollerRect)) {
      visible++;
    } else if (r.top >= scrollerRect.bottom - 0.5) {
      belowViewport++;
    }
    final m = re.firstMatch(text);
    if (m != null) {
      final idx = int.tryParse(m.group(1)!) ?? -1;
      if (idx > maxRowIndex) maxRowIndex = idx;
    }
  }
  return (visible: visible, belowViewport: belowViewport, maxRowIndex: maxRowIndex);
}

void main() {
  Future<void> openLayout(WidgetTester tester, NvCanvasController c) async {
    const surface = Size(420, 900);
    await tester.binding.setSurfaceSize(surface);
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(liveHost(c, size: surface));
    await settle(tester, c);
    await _pressButtonByLabel(tester, c, 'Layout');
  }

  testKitchenSink('Kitchen Sink VirtualList modes render visible rows inside scroll viewports', (tester, c) async {
    await openLayout(tester, c);

    // 1. Primary 1,000-row VirtualList: Jump #500 + Prepend +3.
    _expectRowVisibleInScroller(c, 'Row #0 — Variable Height Telemetry Entry');
    await _pressButtonByLabel(tester, c, 'Jump #500');
    _expectRowVisibleInScroller(c, 'Row #500 — Variable Height Telemetry Entry');
    await _pressButtonByLabel(tester, c, 'Prepend +3');
    _expectRowVisibleInScroller(c, 'Row #503 — Variable Height Telemetry Entry');

    // 2. Auto-Measured Feed: expand Feed Card #1 via live 2-pass on_layout.
    _expectRowVisibleInScroller(c, 'Feed Card #0');
    _expectRowVisibleInScroller(c, 'Feed Card #1');
    final card1BeforeH = c.withTree((t) {
      final slot = _pressableAncestor(t, _findTextNode(t, 'Feed Card #1', exact: true));
      return t.rectOf(slot).height;
    });
    await _pressButtonByLabel(tester, c, 'Feed Card #1');
    _expectRowVisibleInScroller(c, 'Expanded details measured live by on_layout');
    final card1AfterH = c.withTree((t) {
      final slot = _pressableAncestor(t, _findTextNode(t, 'Feed Card #1', exact: true));
      return t.rectOf(slot).height;
    });
    expect(card1AfterH, greaterThan(card1BeforeH), reason: 'expanding Feed Card #1 must reflow taller');

    // 3. Horizontal Carousel: Card #60.
    await _pressButtonByLabel(tester, c, 'Carousel');
    await _pressButtonByLabel(tester, c, 'Card #60');
    _expectRowVisibleInScroller(c, 'Slide #60');

    // 4. Masonry Waterfall.
    await _pressButtonByLabel(tester, c, 'Masonry');
    _expectRowVisibleInScroller(c, 'Tile #0');
    _expectRowVisibleInScroller(c, 'Tile #1');

    // 5. Slivers + Sticky Headers.
    await _pressButtonByLabel(tester, c, 'Slivers + Sticky');
    _expectRowVisibleInScroller(c, 'Hero Banner Sliver');
    _expectRowVisibleInScroller(c, 'Pinned Section 1 — Featured Grid');
    _expectRowVisibleInScroller(c, 'Grid Card #0');

    // 6. Streaming Chat (InitialAnchor::End + Append).
    await _pressButtonByLabel(tester, c, 'Streaming Chat');
    _expectRowVisibleInScroller(c, 'Message #24 — un-inverted streaming timeline');
    await _pressButtonByLabel(tester, c, '+ Append Message');
    _expectRowVisibleInScroller(c, 'Streamed reply #25');

    // 7. Recycled 100k: Jump #50k and Jump #99,999.
    await _pressButtonByLabel(tester, c, 'Recycled 100k');
    _expectRowVisibleInScroller(c, 'Recycled Row #00000');
    await _pressButtonByLabel(tester, c, 'Jump #50k');
    _expectRowVisibleInScroller(c, 'Recycled Row #50000');
    await _pressButtonByLabel(tester, c, 'Jump #99,999');
    _expectRowVisibleInScroller(c, 'Recycled Row #99999');
  });

  Future<void> checkLookahead(WidgetTester tester, NvCanvasController c, {required bool delayed}) async {
    await openLayout(tester, c);

    final scrollerId = c.withTree((t) {
      final slot = _findTextNode(t, 'Row #0 — Variable Height Telemetry Entry');
      expect(slot, isNot(0));
      final sc = _scrollAncestor(t, slot);
      expect(sc, isNot(0));
      expect(t.wantsScrollPrepare(sc), isTrue, reason: 'VirtualList must subscribe to ScrollEvent::Prepare');
      return t.s.nodeId(sc);
    });

    // Rapid wheel steps: each single 16ms frame ticks BEFORE paint via SchedulerBinding transient
    // callbacks, keeping visible rows mounted on every single frame (zero blank frames).
    var prevY = 0.0;
    final steps = delayed ? 1 : 12;
    for (var step = 0; step < steps; step++) {
      expect(c.dispatchWheel(scrollerId, const Offset(0, 180), timestampUs: _nowUs(tester)), isTrue);
      await tester.pump(const Duration(milliseconds: 16));
      expect(c.lastError, isNull);
      final (:offsetY, :visibleRows) = c.withTree((t) {
        final sc = t.s.indexOf(scrollerId);
        expect(sc, greaterThan(0));
        return (
          offsetY: t.scrollShift(sc).dy,
          visibleRows: _rowStatsInScroller(t, sc, 'Row #').visible,
        );
      });
      expect(offsetY, greaterThan(prevY), reason: 'scroll step $step must advance scroll offset');
      expect(visibleRows, greaterThanOrEqualTo(2), reason: 'step $step must not blank the viewport');
      prevY = offsetY;
    }

    // Advance the same frame clock used for wheel and prepare timestamps past the fling deadline.
    if (delayed) {
      await tester.pump(const Duration(milliseconds: 150));
    } else {
      // Ten 16 ms frames also take the rapid sequence past the 150 ms deadline.
      await settle(tester, c, frames: 10);
    }
    final beforePrepare = c.withTree((t) {
      final sc = t.s.indexOf(scrollerId);
      return (
        offsetY: t.scrollShift(sc).dy,
        vpRect: t.rectOf(sc),
        stats: _rowStatsInScroller(t, sc, 'Row #'),
      );
    });
    expect(
      c.dispatchScrollPrepare(
        scrollerId,
        0.0,
        beforePrepare.offsetY + beforePrepare.vpRect.height,
        beforePrepare.vpRect.width,
        beforePrepare.vpRect.height * 2.0,
        timestampUs: _nowUs(tester),
      ),
      isTrue,
    );
    if (delayed) {
      // A cross-axis resize forces reconciliation even when no native animation is running.
      final viewport = beforePrepare.vpRect;
      c.dispatch([RuntimeEvent.resize(scrollerId, viewport.width - 1, viewport.height, timestampUs: _nowUs(tester))]);
    }
    await tester.pump(const Duration(milliseconds: 16));
    expect(c.lastError, isNull);
    final afterPrepare = c.withTree((t) {
      final sc = t.s.indexOf(scrollerId);
      return (
        offsetY: t.scrollShift(sc).dy,
        stats: _rowStatsInScroller(t, sc, 'Row #'),
      );
    });
    expect(
      afterPrepare.offsetY,
      closeTo(beforePrepare.offsetY, 0.5),
      reason: 'ScrollEvent::Prepare must not mutate scroll offset',
    );
    expect(afterPrepare.stats.visible, greaterThanOrEqualTo(2));
    expect(
      afterPrepare.stats.belowViewport,
      greaterThan(beforePrepare.stats.belowViewport),
      reason: 'ScrollEvent::Prepare must mount additional lookahead rows below the viewport',
    );
    expect(
      afterPrepare.stats.maxRowIndex,
      greaterThan(beforePrepare.stats.maxRowIndex),
      reason: 'ScrollEvent::Prepare must extend max mounted row index ahead of the viewport',
    );
  }

  testKitchenSink('rapid wheel steps keep visible rows and honor disjoint lookahead',
      (tester, c) => checkLookahead(tester, c, delayed: false));
  testKitchenSink('a fresh prepare after 150 ms of wheel inactivity survives the next frame',
      (tester, c) => checkLookahead(tester, c, delayed: true));
}
