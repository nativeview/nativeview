import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_text_input_flutter/nativeview_text_input_flutter.dart';

final _textInputShape = TableShape(
  TextInputTable.key,
  TextInputTable.words,
  !TextInputTable.dense,
  TextInputTable.defaults,
);

NvSceneTree _buildInputTree({
  required String value,
  bool secure = false,
  int inputKind = NvInputKind.text,
  String placeholder = '',
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 220, 60));
  final input = b.node(const Rect.fromLTWH(10, 10, 200, 40), parent: root);
  b
    ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
    ..explicit(typographyShape, root, <FieldSpec>[TypographyTable.color, TypographyTable.fontSize])
    ..bits(typographyShape, root, TypographyTable.color, packRgba(20, 20, 20))
    ..f32(typographyShape, root, TypographyTable.fontSize, 14)
    ..str(_textInputShape, input, TextInputTable.value, value)
    ..bits(_textInputShape, input, TextInputTable.secure, secure ? 1 : 0)
    ..bits(_textInputShape, input, TextInputTable.inputKind, inputKind)
    ..str(_textInputShape, input, TextInputTable.placeholder, placeholder);
  return b.tree();
}

void _paintOnce(NvScenePainter painter, NvSceneTree tree) {
  final recorder = ui.PictureRecorder();
  painter.paint(Canvas(recorder), tree, Offset.zero);
  recorder.endRecording().dispose();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('NvTextInputTablePainter bypasses cache for secure and password inputs', () {
    final tablePainter = NvTextInputTablePainter();
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[tablePainter]);
    addTearDown(scenePainter.dispose);

    _paintOnce(scenePainter, _buildInputTree(value: 'TopSecret#1!', secure: true));
    expect(tablePainter.cachedPainterCount, 0);
    expect(tablePainter.containsCachedText('TopSecret#1!'), isFalse);
    expect(tablePainter.containsCachedText('••••••••••••'), isFalse);

    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'AnotherSecret#2!', inputKind: NvInputKind.password),
    );
    expect(tablePainter.cachedPainterCount, 0);
    expect(tablePainter.containsCachedText('AnotherSecret#2!'), isFalse);
  });

  test('NvTextInputTablePainter immediately evicts cached plaintext when toggling secure false -> true', () {
    final tablePainter = NvTextInputTablePainter();
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[tablePainter]);
    addTearDown(scenePainter.dispose);

    // Frame 1: plain text populates _cache.
    _paintOnce(scenePainter, _buildInputTree(value: 'InitiallyPlainSecret', secure: false));
    expect(tablePainter.cachedPainterCount, 1);
    expect(tablePainter.containsCachedText('InitiallyPlainSecret'), isTrue);

    // Frame 2: same node toggles `secure: false -> true`. Its previously cached plaintext
    // TextPainter MUST be evicted immediately during paint (without waiting for a later frame).
    _paintOnce(scenePainter, _buildInputTree(value: 'InitiallyPlainSecret', secure: true));
    expect(tablePainter.cachedPainterCount, 0);
    expect(tablePainter.containsCachedText('InitiallyPlainSecret'), isFalse);
    expect(tablePainter.containsCachedText('••••••••••••••••••••'), isFalse);

    // Toggling back to non-secure caches normally again, and switching to password inputKind evicts.
    _paintOnce(scenePainter, _buildInputTree(value: 'PlainAgain', secure: false));
    expect(tablePainter.cachedPainterCount, 1);
    expect(tablePainter.containsCachedText('PlainAgain'), isTrue);

    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'PlainAgain', inputKind: NvInputKind.password),
    );
    expect(tablePainter.cachedPainterCount, 0);
    expect(tablePainter.containsCachedText('PlainAgain'), isFalse);
  });
}
