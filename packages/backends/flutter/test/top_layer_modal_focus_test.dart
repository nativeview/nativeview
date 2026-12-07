// Live `libnv_runtime` + Flutter `NvCanvasController` modal focus contract: nested modals, a
// popover inside a modal, and closing a modal whose opener was removed.
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

(List<Uint8List>, Map<String, int>) _modalFocusFixture() {
  final bin = Platform.environment['NV_HOST_FIXTURES_BIN'] ??
      '${Directory.current.path}/../../../target/debug/nativeview-host-fixtures';
  if (!File(bin).existsSync()) {
    throw StateError('$bin not found: set NV_HOST_FIXTURES_BIN or run `cargo build -p nativeview-host-fixtures`');
  }
  final dir = Directory.systemTemp.createTempSync('nv_mf_');
  try {
    final r = Process.runSync(bin, [dir.path]);
    expect(r.exitCode, 0, reason: '${r.stderr}');
    final ids = {
      for (final line in File('${dir.path}/modal_focus.ids').readAsLinesSync())
        if (line.contains('=')) line.split('=')[0]: int.parse(line.split('=')[1]),
    };
    final frames = [
      for (var i = 0; i <= 8; i++) Uint8List.fromList(File('${dir.path}/modal_focus_$i.nv02').readAsBytesSync()),
    ];
    return (frames, ids);
  } finally {
    dir.deleteSync(recursive: true);
  }
}

void main() {
  late NvCanvasController c;
  final seen = <RuntimeEvent>[];

  setUp(() {
    c = NvCanvasController.open(runtimeLibrary: runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'))..onEvent = seen.add;
    seen.clear();
  });

  tearDown(() {
    if (!c.isDisposed) {
      c.dispose();
    }
  });

  testWidgets('nested modals, popover inside a modal, and removed opener settle focus cleanly', (tester) async {
    await tester.pumpWidget(liveHost(c, autofocus: true));
    final (frames, ids) = _modalFocusFixture();
    final opener = ids['opener']!;
    final outerBtn = ids['outer_btn']!;
    final innerBtn = ids['inner_btn']!;
    final popBtn = ids['pop_btn']!;

    Future<void> submit(int index) async {
      c.submitFrame(frames[index]);
      await settle(tester, c);
    }

    // 0. Closed: focus the background opener.
    await submit(0);
    c.reportFocus(opener, focused: true);
    await settle(tester, c);
    expect(c.focusedNodeId, opener);

    // 1. Outer modal opens -> traps into outerBtn.
    await submit(1);
    expect(c.focusedNodeId, outerBtn, reason: 'opening outer modal traps focus into outerBtn');

    // 2. Nested inner modal opens -> traps into innerBtn; closing inner restores outerBtn.
    await submit(2);
    expect(c.focusedNodeId, innerBtn, reason: 'nested modal traps focus into innerBtn');
    await submit(3);
    expect(c.focusedNodeId, outerBtn, reason: 'closing nested modal restores opener in outer modal');

    // 3. Popover inside outer modal is in active layer; focusing popBtn and closing restores outerBtn.
    await submit(4);
    c.reportFocus(popBtn, focused: true);
    await settle(tester, c);
    expect(c.focusedNodeId, popBtn, reason: 'popover inside modal accepts focus in active layer');
    await submit(5);
    expect(c.focusedNodeId, outerBtn, reason: 'closing popover inside modal restores modal opener');

    // 4. Closing outer modal restores background opener.
    await submit(6);
    expect(c.focusedNodeId, opener, reason: 'closing outer modal restores background opener');

    // 5. Reopen outer modal, then close it while removing opener -> blurs cleanly to 0 with Blur event.
    await submit(7);
    expect(c.focusedNodeId, outerBtn);
    seen.clear();
    await submit(8);
    expect(c.focusedNodeId, 0, reason: 'closing modal whose opener was removed blurs');
    expect(seen.any((e) => e.interaction == NvInteractionEvent.blur && e.nodeId == outerBtn), isTrue);
  });

  testWidgets('submitFrame handles listener disposal, post-dispose calls, and re-entrant overlay updates cleanly', (tester) async {
    final (frames, ids) = _modalFocusFixture();
    final opener = ids['opener']!;
    final outerBtn = ids['outer_btn']!;
    final innerBtn = ids['inner_btn']!;

    // 1. Re-entrant submitFrame inside a focusedNode listener updates overlays and emits a single notifyListeners().
    var notifies = 0;
    c.addListener(() => notifies++);
    c.submitFrame(frames[0]);
    c.reportFocus(opener, focused: true);
    notifies = 0;

    var injectedNested = false;
    void onFocusChanged() {
      if (!injectedNested && c.focusedNodeId == outerBtn) {
        injectedNested = true;
        c.submitFrame(frames[2]); // re-entrantly opens nested modal while settling outer modal!
      }
    }

    c.focusedNode.addListener(onFocusChanged);
    c.submitFrame(frames[1]);
    c.focusedNode.removeListener(onFocusChanged);
    expect(injectedNested, isTrue);
    expect(c.focusedNodeId, innerBtn, reason: 're-entrant frame opening nested modal settles into innerBtn');
    expect(notifies, 1, reason: 'nested _absorbFrame coalesces into a single notifyListeners()');

    // Closing nested modal still restores outerBtn because re-entrant update was not dropped!
    c.submitFrame(frames[3]);
    expect(c.focusedNodeId, outerBtn, reason: 're-entrant modal opener preserved on stack');

    // 2. Disposing controller inside an event listener mid-_absorbFrame skips withTree() and notifyListeners() cleanly.
    c.onEvent = (ev) {
      seen.add(ev);
      if (!c.isDisposed) c.dispose();
    };
    expect(() => c.submitFrame(frames[6]), returnsNormally);
    expect(c.isDisposed, isTrue);

    // 3. submitFrame after dispose is a safe no-op.
    expect(() => c.submitFrame(frames[0]), returnsNormally);
  });
}
