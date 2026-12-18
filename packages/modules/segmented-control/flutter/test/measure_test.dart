import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_segmented_control_flutter/nativeview_segmented_control_flutter.dart';

final _segShape = TableShape(
  SegmentedControlTable.key,
  SegmentedControlTable.words,
  !SegmentedControlTable.dense,
  SegmentedControlTable.defaults,
);

// FlutterTest font: every glyph is `fontSize` wide and tall.
NvLeafMeasureSize _textMeasurer(String text, {required double fontSize, int fontWeight = 400, double maxWidth = 0}) =>
    NvLeafMeasureSize(text.length * fontSize, fontSize);

NvLeafMeasureInput _input(
  List<String> labels, {
  int selected = -1,
  int flags = 0,
  int availWidthKind = nvAvailSpaceMaxContent,
  double borderWidth = 0.0,
}) =>
    leafMeasureInput(
      SegmentedControlTable.words,
      strs: <FieldSpec, String>{SegmentedControlTable.sizingLabels: labels.join('\n')},
      bits: <FieldSpec, int>{SegmentedControlTable.selectedIndex: selected},
      flags: flags,
      availWidthKind: availWidthKind,
      borderWidth: borderWidth,
      fontSize: 13.0,
      fontWeight: 500,
    );

/// Mounts the overlay for one control showing [labels] in a [size] node and returns its button.
Future<RenderBox> _mount(WidgetTester tester, List<String> labels, Size size) async {
  final optBytes = encodeSegmentedOptions(<NvSegmentOption>[
    for (final l in labels) NvSegmentOption(value: l, label: l),
  ])!;
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 600, 100));
  final seg = b.node(Rect.fromLTWH(10, 10, size.width, size.height), parent: root);
  b
    ..pinSlot(_segShape, 24)
    ..bits(_segShape, seg, SegmentedControlTable.options, 10)
    ..bits(_segShape, seg, SegmentedControlTable.selectedIndex, 0)
    ..primarySlot(seg, 24);
  final controller = FakeNvCanvasController(b.build());
  controller.payloads[10] = (SegmentedControlTable.optionsResourceKind, optBytes);
  addTearDown(controller.dispose);
  await tester.pumpWidget(MaterialApp(
    home: Scaffold(
      body: SizedBox(
        width: 600,
        height: 100,
        child: NvCanvasView(
          controller: controller,
          overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSegmentedControlFlutterOverlay()],
        ),
      ),
    ),
  ));
  await tester.pumpAndSettle();
  return tester.renderObject<RenderBox>(find.byType(SegmentedButton<int>));
}

void main() {
  const overlay = NvSegmentedControlFlutterOverlay();
  const labels = <String>['Day', 'Week', 'Month'];
  // Glyph advance in a segment: the label font size plus the `labelLarge` letter spacing the
  // segment's text style inherits.
  final advance = 13.0 + (ThemeData().typography.englishLike.labelLarge!.letterSpacing ?? 0.0);

  testWidgets('measureLeaf sizes the control to the mounted SegmentedButton\'s natural box', (tester) async {
    final size = overlay.measureLeaf(_input(labels, selected: 0), _textMeasurer)!;
    final button = await _mount(tester, labels, size);
    expect(tester.takeException(), isNull);
    // The node box is exactly the button's own (shrink-wrapped) size, which it fills when mounted.
    expect(button.getDryLayout(const BoxConstraints()), size);
    expect(button.size, size);
    // Every label renders whole (no ellipsis) at its font size.
    for (final l in labels) {
      expect(tester.getSize(find.text(l)).width, closeTo(l.length * advance, 0.01), reason: l);
    }
  });

  testWidgets('measureLeaf widens with the widest label and keeps one natural height', (tester) async {
    final short = overlay.measureLeaf(_input(<String>['A', 'B']), _textMeasurer)!;
    final long = overlay.measureLeaf(_input(<String>['A', 'Fortnightly']), _textMeasurer)!;
    expect(long.height, short.height);
    expect(long.width, greaterThan(short.width));
    // Equal segments: both widen to fit the widest label.
    expect(long.width, greaterThanOrEqualTo(2 * 'Fortnightly'.length * 13.0));
  });

  testWidgets('measureLeaf keeps the content-box contract: authored border, min-content, visual children',
      (tester) async {
    final natural = overlay.measureLeaf(_input(labels), _textMeasurer)!;
    // A 3 px authored border is drawn by the segments and excluded from the content box.
    final bordered = overlay.measureLeaf(_input(labels, borderWidth: 3.0), _textMeasurer)!;
    // The segments paint their side inside their own box: the node's natural border box is unchanged.
    expect(bordered, Size(natural.width - 6.0, natural.height - 6.0));
    final min = overlay.measureLeaf(_input(labels, availWidthKind: nvAvailSpaceMinContent), _textMeasurer)!;
    expect(min.width,
        math.min(natural.width, 3 * nvSegmentedControlMinSegmentWidth + 2 * nvSegmentedControlInnerInset));
    expect(overlay.measureLeaf(_input(labels, flags: nvLeafMeasureHasVisualChildren), _textMeasurer), isNull);
  });

  testWidgets('measureLeaf with no segments falls back to the content measure at the last natural height',
      (tester) async {
    final natural = overlay.measureLeaf(_input(labels), _textMeasurer)!;
    final empty = overlay.measureLeaf(_input(const <String>[]), _textMeasurer)!;
    expect(empty.height, natural.height);
    expect(empty.width, nvSegmentedControlMinSegmentWidth + 2 * nvSegmentedControlInnerInset);
  });
}
