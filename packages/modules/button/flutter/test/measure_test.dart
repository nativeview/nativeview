import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_button_flutter/nativeview_button_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

// FlutterTest font: every glyph is `fontSize` wide and tall.
NvLeafMeasureSize _textMeasurer(String text, {required double fontSize, int fontWeight = 400, double maxWidth = 0}) =>
    NvLeafMeasureSize(text.length * fontSize, fontSize);

void main() {
  test('loading keeps the measured size', () {
    for (final label in <String>['Save changes', 'i', '']) {
      final sizes = <int>[0, 1].map((loading) => const NvButtonFlutterOverlay().measureLeaf(
            leafMeasureInput(
              ButtonTable.words,
              strs: <FieldSpec, String>{ButtonTable.label: label},
              bits: <FieldSpec, int>{ButtonTable.size: NvButtonSize.md, ButtonTable.loading: loading},
              availWidthKind: nvAvailSpaceMaxContent,
            ),
            _textMeasurer,
          )!);
      expect(sizes.last, sizes.first, reason: label);
    }
  });
}
