import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_select_flutter/nativeview_select_flutter.dart';

final _selectShape = TableShape(SelectTable.key, SelectTable.words, !SelectTable.dense, SelectTable.defaults);

// FlutterTest font: every glyph is `fontSize` wide and tall.
NvLeafMeasureSize _textMeasurer(String text, {required double fontSize, int fontWeight = 400, double maxWidth = 0}) =>
    NvLeafMeasureSize(text.length * fontSize, fontSize);

NvLeafMeasureInput _input(
  List<String> labels, {
  String placeholder = '',
  int selected = -1,
  int flags = 0,
  int availWidthKind = nvAvailSpaceMaxContent,
  double borderWidth = 0.0,
}) =>
    leafMeasureInput(
      SelectTable.words,
      strs: <FieldSpec, String>{SelectTable.sizingLabels: labels.join('\n'), SelectTable.placeholder: placeholder},
      bits: <FieldSpec, int>{SelectTable.selectedIndex: selected},
      flags: flags,
      availWidthKind: availWidthKind,
      borderWidth: borderWidth,
    );

void main() {
  const overlay = NvSelectFlutterOverlay();
  // Flutter's dense `DropdownButton` height: the taller of its 24 px dense floor, its icon, and the
  // theme's `titleMedium` line (16 px x 1.5).
  final denseHeight = math.max(24.0, nvSelectChevronSize + 4.0);
  // Glyph advance in the trigger: the label font size plus the `titleMedium` letter spacing the
  // dropdown's text style inherits.
  final advance = nvSelectFontSize + (ThemeData().typography.englishLike.titleMedium!.letterSpacing ?? 0.0);

  testWidgets('measureLeaf sizes the trigger to the real dense DropdownButton, not the policy height', (tester) async {
    final short = overlay.measureLeaf(_input(<String>['Alpha']), _textMeasurer)!;
    final long = overlay.measureLeaf(_input(<String>['Alpha', 'Gamma Delta']), _textMeasurer)!;

    // Default 1 px trigger border around the dropdown's own height.
    expect(short.height, denseHeight + 2.0);
    expect(long.height, short.height);
    // The widest label sizes the trigger: 6 more glyphs (natural widths are rounded up).
    expect(long.width - short.width, closeTo(6 * advance, 1.0));
    expect(long.width, greaterThanOrEqualTo(11 * advance + nvSelectPaddingX * 2.0 + 2.0));
  });

  testWidgets('measureLeaf fits the placeholder only while no option is selected', (tester) async {
    const placeholder = 'Choose an option please';
    final unselected = overlay.measureLeaf(_input(<String>['Alpha'], placeholder: placeholder), _textMeasurer)!;
    final selected =
        overlay.measureLeaf(_input(<String>['Alpha'], placeholder: placeholder, selected: 0), _textMeasurer)!;
    final bare = overlay.measureLeaf(_input(<String>['Alpha']), _textMeasurer)!;
    expect(unselected.width - bare.width, closeTo((placeholder.length - 'Alpha'.length) * advance, 1.0));
    expect(selected, bare);
  });

  testWidgets('measureLeaf keeps the content-box contract: authored border, min-content, visual children',
      (tester) async {
    // A 3 px authored border is drawn by the trigger and excluded from the content box.
    final bordered = overlay.measureLeaf(_input(<String>['Alpha'], borderWidth: 3.0), _textMeasurer)!;
    expect(bordered.height, denseHeight);
    final min = overlay.measureLeaf(_input(<String>['Alpha Beta Gamma'], availWidthKind: nvAvailSpaceMinContent),
        _textMeasurer)!;
    expect(min.width, nvSelectMinWidth);
    expect(overlay.measureLeaf(_input(<String>['Alpha'], flags: nvLeafMeasureHasVisualChildren), _textMeasurer),
        isNull);
  });

  testWidgets('the mounted trigger fits the measured box: full labels, dropdown at its natural height',
      (tester) async {
    const labels = <String>['Alpha', 'Gamma Delta'];
    final size = overlay.measureLeaf(_input(labels, selected: 1), _textMeasurer)!;
    final optBytes = encodeSelectOptions(<NvSelectOption>[
      for (final l in labels) NvSelectOption(value: l, label: l),
    ])!;

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 400, 100));
    final sel = b.node(Rect.fromLTWH(10, 10, size.width, size.height), parent: root);
    b
      ..pinSlot(_selectShape, 24)
      ..bits(_selectShape, sel, SelectTable.options, 10)
      ..bits(_selectShape, sel, SelectTable.selectedIndex, 1)
      ..primarySlot(sel, 24);
    final controller = FakeNvCanvasController(b.build());
    controller.payloads[10] = (SelectTable.optionsResourceKind, optBytes);
    addTearDown(controller.dispose);

    await tester.pumpWidget(MaterialApp(
      home: Scaffold(
        body: SizedBox(
          width: 400,
          height: 100,
          child: NvCanvasView(
            controller: controller,
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSelectFlutterOverlay()],
          ),
        ),
      ),
    ));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);

    final dropdown = tester.renderObject<RenderBox>(find.byType(DropdownButton<int>));
    expect(dropdown.size.height, denseHeight);
    expect(dropdown.getDryLayout(BoxConstraints(maxWidth: dropdown.size.width)).height + 2.0, size.height);
    // The selected (widest) label renders whole: no ellipsis.
    expect(tester.getSize(find.text('Gamma Delta').first).width, closeTo(11 * advance, 0.01));
  });
}
