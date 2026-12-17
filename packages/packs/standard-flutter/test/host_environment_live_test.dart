// Live `libnv_runtime` + docs-site app through `NvCanvasView` with the standard Flutter leaves:
// the view reports `nvHostToolkitFlutter` and the table of every registered painter, layer painter
// and overlay, so the docs language menu and the settings panel's segmented controls and switches
// are the Flutter leaves (`DropdownButton`, `SegmentedButton`, `Switch`) only for reported tables.
// Libraries: `NV_RUNTIME_LIB` / `NV_DOCS_SITE_LIB`, else `<repo>/target/debug`
// (`cargo build -p nativeview-runtime-cdylib -p nativeview-docs-site-cdylib`).
import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

String _lib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) return fromEnv;
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  final path = '${Directory.current.path}/../../../target/debug/$name';
  if (!File(path).existsSync()) {
    throw StateError('$name not found: set $env or run `cargo build -p nativeview-runtime-cdylib -p nativeview-docs-site-cdylib`');
  }
  return path;
}

NvCanvasController _openDocs() => NvCanvasController.open(
      runtimeLibrary: _lib('NV_RUNTIME_LIB', 'nv_runtime'),
      app: ffi.DynamicLibrary.open(_lib('NV_DOCS_SITE_LIB', 'nativeview_docs_site_cdylib')),
    );

Widget _host(NvCanvasController c, {List<NvTablePainter>? painters, List<NvTableOverlay<NvOverlayNodeSnapshot>>? overlays}) =>
    MaterialApp(
      home: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: 1280,
          height: 800,
          child: NvCanvasView(
            controller: c,
            tablePainters: painters,
            layerPainters: standardFlutterLayerPainters(),
            overlays: overlays,
          ),
        ),
      ),
    );

Future<void> _settle(WidgetTester tester, NvCanvasController c) async {
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 16));
  }
  expect(c.lastError, isNull);
}

/// Scene index of the live node tagged [testId] (`-1` when absent).
int _indexOf(NvCanvasController c, String testId) => c.withTree((t) {
      final table = t.s.findTable(DebugIdTable.key);
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        final r = t.s.rowOf(table, i);
        if (t.s.isLive(i) && r >= 0 && t.s.str(table!, r, DebugIdTable.testId) == testId) return i;
      }
      return -1;
    });

/// Whether the node tagged [testId] (or one of its descendants) carries a row of [table].
bool _realizedAs(NvCanvasController c, String testId, Key64 table) {
  final root = _indexOf(c, testId);
  expect(root, isNot(-1), reason: '$testId is published');
  return c.withTree((t) {
    final reader = t.s.findTable(table);
    if (reader == null || reader.rowCount == 0) return false;
    final stack = <int>[root];
    while (stack.isNotEmpty) {
      final i = stack.removeLast();
      if (t.s.rowOf(reader, i) >= 0) return true;
      for (final child in t.s.children(i)) {
        final ci = t.s.indexOf(child);
        if (ci > 0) stack.add(ci);
      }
    }
    return false;
  });
}

int _rows(NvCanvasController c, Key64 table) => c.withTree((t) => t.s.findTable(table)?.rowCount ?? 0);

Future<void> _openSettings(WidgetTester tester, NvCanvasController c) async {
  final toggle = _indexOf(c, 'docs-workbench-toggle');
  expect(toggle, isNot(-1), reason: 'settings toggle is published');
  await tester.tapAt(c.withTree((t) => t.visualRect(toggle).center));
  await _settle(tester, c);
}

void main() {
  late NvCanvasController c;
  setUp(() => c = _openDocs());
  tearDown(() {
    if (!c.isDisposed) c.dispose();
  });

  testWidgets('the standard leaves make the language menu and settings controls Flutter widgets', (tester) async {
    final painters = standardFlutterTablePainters();
    final overlays = standardFlutterOverlays();
    await tester.pumpWidget(_host(c, painters: painters, overlays: overlays));
    await _settle(tester, c);

    // One report: every painter, layer painter and overlay table, first registration first, once.
    final expected = <Key64>{
      for (final leaf in <NvTableLeaf>[...painters, ...standardFlutterLayerPainters(), ...overlays]) leaf.tableKey,
    }.toList();
    expect(c.reportedHostTables, expected);
    expect(c.reportedHostTables, containsAll(<Key64>[SelectTable.key, SegmentedControlTable.key, ToggleTable.key]));

    expect(_realizedAs(c, 'docs-language', SelectTable.key), isTrue, reason: 'language menu is an nv.select leaf');
    expect(find.byType(DropdownButton<int>), findsOneWidget, reason: 'the select overlay mounts a DropdownButton');

    await _openSettings(tester, c);
    for (final id in const ['docs-theme-mode', 'docs-workbench-look', 'docs-workbench-text-scale']) {
      expect(_realizedAs(c, id, SegmentedControlTable.key), isTrue, reason: '$id is an nv.segmented_control leaf');
    }
    expect(find.byType(SegmentedButton<int>), findsNWidgets(3));
    expect(_rows(c, ToggleTable.key), greaterThan(0), reason: 'settings switches are nv.toggle leaves');
    expect(find.byWidgetPredicate((w) => w is Switch), findsWidgets);

    // The drawn popover paints above the language menu's widget: where they overlap, the menu is
    // clipped out and presses reach the canvas; outside, the menu stays interactive.
    final menuIdx = _indexOf(c, 'docs-language'), panelIdx = _indexOf(c, 'docs-workbench-panel');
    final (menu, panel) = c.withTree((t) => (t.visualRect(menuIdx), t.visualRect(panelIdx)));
    final overlap = menu.intersect(panel);
    expect(overlap.isEmpty, isFalse, reason: 'the settings popover covers part of the language menu');
    final dropdown = tester.renderObject(find.byType(DropdownButton<int>));
    bool hitsMenu(Offset p) => tester.hitTestOnBinding(p).path.any((e) => identical(e.target, dropdown));
    expect(hitsMenu(overlap.center), isFalse, reason: 'covered part of the menu is clipped out');
    final uncovered = Rect.fromLTRB(menu.left, menu.top, panel.left, menu.bottom);
    if (!uncovered.isEmpty) expect(hitsMenu(uncovered.center), isTrue, reason: 'the rest of the menu stays interactive');
  });

  testWidgets('tables the host does not realize stay drawn', (tester) async {
    bool keep(NvTableLeaf l) => l.tableKey != SelectTable.key && l.tableKey != SegmentedControlTable.key;
    await tester.pumpWidget(_host(c,
        painters: standardFlutterTablePainters().where(keep).toList(), overlays: standardFlutterOverlays().where(keep).toList()));
    await _settle(tester, c);

    expect(c.reportedHostTables, isNot(contains(SelectTable.key)));
    expect(c.reportedHostTables, contains(ToggleTable.key));
    expect(_indexOf(c, 'docs-language'), isNot(-1), reason: 'the drawn language menu is still there');
    expect(_rows(c, SelectTable.key), 0, reason: 'no nv.select row without the leaf');
    expect(find.byType(DropdownButton<int>), findsNothing);

    await _openSettings(tester, c);
    expect(_rows(c, SegmentedControlTable.key), 0);
    expect(_rows(c, ToggleTable.key), greaterThan(0), reason: 'reported nv.toggle stays native');
  });

  testWidgets('a view with no leaves reports the toolkit with no tables', (tester) async {
    expect(c.reportedHostTables, isEmpty, reason: 'session start reports the toolkit before any view');
    await tester.pumpWidget(_host(c));
    await _settle(tester, c);
    expect(c.reportedHostTables, <Key64>[for (final l in standardFlutterLayerPainters()) l.tableKey]);
    expect(_rows(c, SelectTable.key), 0);
  });

  testWidgets('a changed leaf set is re-reported and the next attached app mounts with it', (tester) async {
    bool noSelect(NvTableLeaf l) => l.tableKey != SelectTable.key;
    final painters = standardFlutterTablePainters();
    final overlays = standardFlutterOverlays();
    await tester.pumpWidget(_host(c, painters: painters.where(noSelect).toList(), overlays: overlays.where(noSelect).toList()));
    await _settle(tester, c);
    expect(c.reportedHostTables, isNot(contains(SelectTable.key)));
    expect(_rows(c, SelectTable.key), 0);

    await tester.pumpWidget(_host(c, painters: painters, overlays: overlays));
    await _settle(tester, c);
    expect(c.reportedHostTables, contains(SelectTable.key));

    // Controls choose their leaf when they mount; the runtime replays the latest report to the
    // next app it attaches.
    c.attachApp(ffi.DynamicLibrary.open(_lib('NV_DOCS_SITE_LIB', 'nativeview_docs_site_cdylib')));
    await _settle(tester, c);
    expect(_realizedAs(c, 'docs-language', SelectTable.key), isTrue);
    expect(find.byType(DropdownButton<int>), findsOneWidget);

    // Rebuilding with equal leaves (fresh instances) is not a change.
    final before = c.reportedHostTables;
    await tester.pumpWidget(_host(c, painters: standardFlutterTablePainters(), overlays: standardFlutterOverlays()));
    await _settle(tester, c);
    expect(identical(c.reportedHostTables, before), isTrue, reason: 'unchanged set is not re-sent');
  });
}
