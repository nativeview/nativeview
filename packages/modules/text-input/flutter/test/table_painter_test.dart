import 'dart:typed_data';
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
  int spansId = 0,
  int frameId = 1,
  List<int> dirtyResources = const <int>[],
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
  if (spansId != 0) {
    b.bits(_textInputShape, input, TextInputTable.spans, spansId);
  }
  return b.tree(frameId: Key64(frameId, 0), dirtyResources: dirtyResources);
}

void _paintOnce(NvScenePainter painter, NvSceneTree tree, {NvSceneResources? resources}) {
  final recorder = ui.PictureRecorder();
  painter.paint(Canvas(recorder), tree, Offset.zero, resources: resources);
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

  test('NvTextInputTablePainter paints rich spans, caches by version, refreshes on dirty/gap, and suppresses passwords',
      () {
    final tablePainter = NvTextInputTablePainter();
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[tablePainter]);
    addTearDown(scenePainter.dispose);

    final blue = packTextInputSpanRgba(37, 99, 235, 255);
    final green = packTextInputSpanRgba(22, 163, 74, 255);
    final red = packTextInputSpanRgba(220, 38, 38, 255);
    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      10: (
        TextInputTable.spansResourceKind,
        encodeTextInputSpans(<NvTextInputSpan>[
          NvTextInputSpan(startByte: 0, endByte: 5, colorRgba: blue, fontWeight: 700, flags: nvTextInputSpanFlagItalic),
        ]),
      ),
    });

    // Frame 1: decodes spans once and paints styled TextSpan children.
    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'Hello world', spansId: 10, frameId: 1),
      resources: resources,
    );
    expect(tablePainter.spansDecodeCount, 1);
    expect(tablePainter.cachedSpansCount, 1);
    expect(tablePainter.cachedPainterCount, 1);
    final span1 = tablePainter.debugCachedTextSpan('Hello world') as TextSpan?;
    expect(span1?.children, isNotNull);
    final children1 = span1!.children!.cast<TextSpan>();
    expect(children1.map((c) => c.text).toList(), <String>['Hello', ' world']);
    expect(children1[0].style?.color, const Color.fromARGB(255, 37, 99, 235));
    expect(children1[0].style?.fontWeight, FontWeight.w700);
    expect(children1[0].style?.fontStyle, FontStyle.italic);

    // Frame 2: unchanged resource hits cache (zero re-decode / re-hash).
    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'Hello world', spansId: 10, frameId: 2),
      resources: resources,
    );
    expect(tablePainter.spansDecodeCount, 1);
    expect(tablePainter.cachedPainterCount, 1);

    // Frame 3: in-place mutation of resource 10 with dirtyResources = [10] retires old version & refreshes.
    resources.map[10] = (
      TextInputTable.spansResourceKind,
      encodeTextInputSpans(<NvTextInputSpan>[
        NvTextInputSpan(startByte: 0, endByte: 5, colorRgba: green, flags: nvTextInputSpanFlagUnderline),
      ]),
    );
    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'Hello world', spansId: 10, frameId: 3, dirtyResources: const <int>[10]),
      resources: resources,
    );
    expect(tablePainter.spansDecodeCount, 2);
    // Frame 4 prunes the previous TextPainter entry; verify active cached span has green + underline.
    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'Hello world', spansId: 10, frameId: 4),
      resources: resources,
    );
    expect(tablePainter.spansDecodeCount, 2);
    expect(tablePainter.cachedPainterCount, 1);
    final span4 = tablePainter.debugCachedTextSpan('Hello world') as TextSpan?;
    final children4 = span4!.children!.cast<TextSpan>();
    expect(children4[0].style?.color, const Color.fromARGB(255, 22, 163, 74));
    expect(children4[0].style?.decoration, TextDecoration.underline);

    // Frame 10 (frame gap without dirtyResources): retires cached version & refreshes.
    resources.map[10] = (
      TextInputTable.spansResourceKind,
      encodeTextInputSpans(<NvTextInputSpan>[
        NvTextInputSpan(startByte: 6, endByte: 11, colorRgba: red),
      ]),
    );
    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'Hello world', spansId: 10, frameId: 10),
      resources: resources,
    );
    expect(tablePainter.spansDecodeCount, 3);
    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'Hello world', spansId: 10, frameId: 11),
      resources: resources,
    );
    final span11 = tablePainter.debugCachedTextSpan('Hello world') as TextSpan?;
    final children11 = span11!.children!.cast<TextSpan>();
    expect(children11.map((c) => c.text).toList(), <String>['Hello ', 'world']);
    expect(children11[1].style?.color, const Color.fromARGB(255, 220, 38, 38));

    // Password / secure inputs with spansId attached strictly suppress spans & evict cached painter.
    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'Hello world', spansId: 10, secure: true, frameId: 12),
      resources: resources,
    );
    expect(tablePainter.cachedPainterCount, 0);
    expect(tablePainter.spansDecodeCount, 3);

    _paintOnce(
      scenePainter,
      _buildInputTree(value: 'Hello world', spansId: 10, inputKind: NvInputKind.password, frameId: 13),
      resources: resources,
    );
    expect(tablePainter.cachedPainterCount, 0);
    expect(tablePainter.spansDecodeCount, 3);
  });
}
