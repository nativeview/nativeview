import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

final _imageShape = TableShape(ImageTable.key, ImageTable.words, !ImageTable.dense, ImageTable.defaults);
final _canvasShape = TableShape(CanvasTable.key, CanvasTable.words, !CanvasTable.dense, CanvasTable.defaults);
final _svgShape = TableShape(SvgTable.key, SvgTable.words, !SvgTable.dense, SvgTable.defaults);
final _toggleShape = TableShape(ToggleTable.key, ToggleTable.words, !ToggleTable.dense, ToggleTable.defaults);
final _gaugeShape = TableShape(GaugeTable.key, GaugeTable.words, !GaugeTable.dense, GaugeTable.defaults);
final _progressShape =
    TableShape(ProgressTable.key, ProgressTable.words, !ProgressTable.dense, ProgressTable.defaults);
final _dateTextShape =
    TableShape(DateTextTable.key, DateTextTable.words, !DateTextTable.dense, DateTextTable.defaults);
final _chartShape = TableShape(ChartTable.key, ChartTable.words, !ChartTable.dense, ChartTable.defaults);
final _blurShape = TableShape(
  BlurSurfaceTable.key,
  BlurSurfaceTable.words,
  !BlurSurfaceTable.dense,
  BlurSurfaceTable.defaults,
);
final _textInputShape = TableShape(
  TextInputTable.key,
  TextInputTable.words,
  !TextInputTable.dense,
  TextInputTable.defaults,
);

Uint8List _solidRedDrawList() {
  final words = <int>[
    1,
    NvDrawOpcode.fillRect,
    (ByteData(4)..setFloat32(0, 0, Endian.little)).getUint32(0, Endian.little),
    (ByteData(4)..setFloat32(0, 0, Endian.little)).getUint32(0, Endian.little),
    (ByteData(4)..setFloat32(0, 50, Endian.little)).getUint32(0, Endian.little),
    (ByteData(4)..setFloat32(0, 50, Endian.little)).getUint32(0, Endian.little),
    0xFF0000FF,
  ];
  final out = Uint8List(words.length * 4);
  final view = ByteData.sublistView(out);
  for (var i = 0; i < words.length; i++) {
    view.setUint32(i * 4, words[i], Endian.little);
  }
  return out;
}

Uint8List _barChartSpecBytes() => const NvChartSpecData(
      kind: NvChartKind.bar,
      xLabels: <String>['A', 'B'],
      series: <NvChartSeries>[
        NvChartSeries(
          name: 'S',
          colorSlot: NvChartColorSlot.series0,
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 40),
            NvChartDataPoint(x: 1, y: 90),
          ],
        ),
      ],
    ).encode();

NvSceneTree _allComponentsScene() {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 400, 200));

  // Row 1 (y=0..100): canvas (0..50), svg (60..160), toggle (170..250), gauge (260..360), image (365..395)
  final canvasNode = b.node(const Rect.fromLTWH(0, 0, 50, 50), parent: root);
  final svgNode = b.node(const Rect.fromLTWH(60, 0, 100, 100), parent: root);
  final toggleNode = b.node(const Rect.fromLTWH(170, 20, 80, 40), parent: root);
  final gaugeNode = b.node(const Rect.fromLTWH(260, 40, 100, 20), parent: root);
  final imageNode = b.node(const Rect.fromLTWH(365, 10, 30, 30), parent: root);

  // Row 2 (y=100..200): progress (0..100), date-text (110..210), chart (220..320), blur split (330..390)
  final progressNode = b.node(const Rect.fromLTWH(0, 140, 100, 20), parent: root);
  final dateNode = b.node(const Rect.fromLTWH(110, 130, 100, 32), parent: root);
  final chartNode = b.node(const Rect.fromLTWH(220, 110, 100, 80), parent: root);
  final blurLeft = b.node(const Rect.fromLTWH(330, 110, 30, 80), parent: root);
  final blurRight = b.node(const Rect.fromLTWH(360, 110, 30, 80), parent: root);
  final blurNode = b.node(const Rect.fromLTWH(340, 120, 40, 60), parent: root);

  b
    ..pinSlot(_canvasShape, 21)
    ..pinSlot(_svgShape, 22)
    ..pinSlot(_toggleShape, 23)
    ..pinSlot(_gaugeShape, 24)
    ..pinSlot(_progressShape, 25)
    ..pinSlot(_dateTextShape, 26)
    ..pinSlot(_chartShape, 27)
    ..pinSlot(_blurShape, 28)
    ..pinSlot(_imageShape, 29)
    ..bits(_canvasShape, canvasNode, CanvasTable.drawList, 1)
    ..primarySlot(canvasNode, 21)
    ..bits(_svgShape, svgNode, SvgTable.picture, 2)
    ..primarySlot(svgNode, 22)
    ..bits(_toggleShape, toggleNode, ToggleTable.checked, 1)
    ..optBits(_toggleShape, toggleNode, ToggleTable.tint, packRgba(34, 197, 94))
    ..primarySlot(toggleNode, 23)
    ..f32(_gaugeShape, gaugeNode, GaugeTable.value, 80)
    ..f32(_gaugeShape, gaugeNode, GaugeTable.max, 100)
    ..bits(_gaugeShape, gaugeNode, GaugeTable.style, NvGaugeStyle.linear)
    ..optBits(_gaugeShape, gaugeNode, GaugeTable.tint, packRgba(16, 185, 129))
    ..primarySlot(gaugeNode, 24)
    ..bits(_imageShape, imageNode, ImageTable.src, 4)
    ..bits(_imageShape, imageNode, ImageTable.fit, NvImageFit.fill)
    ..primarySlot(imageNode, 29)
    ..f32(_progressShape, progressNode, ProgressTable.value, 60)
    ..f32(_progressShape, progressNode, ProgressTable.total, 100)
    ..optBits(_progressShape, progressNode, ProgressTable.tint, packRgba(37, 99, 235))
    ..primarySlot(progressNode, 25)
    ..i64(_dateTextShape, dateNode, DateTextTable.targetEpochS, 1709215509)
    ..bits(_dateTextShape, dateNode, DateTextTable.mode, NvDateTextMode.date)
    ..bits(typographyShape, dateNode, TypographyTable.color, packRgba(220, 38, 38))
    ..f32(typographyShape, dateNode, TypographyTable.fontSize, 16)
    ..explicit(typographyShape, dateNode, <FieldSpec>[TypographyTable.color, TypographyTable.fontSize])
    ..primarySlot(dateNode, 26)
    ..bits(_chartShape, chartNode, ChartTable.spec, 3)
    ..primarySlot(chartNode, 27)
    ..bits(visualShape, blurLeft, VisualTable.background, packRgba(255, 0, 0))
    ..bits(visualShape, blurRight, VisualTable.background, packRgba(0, 0, 255))
    ..bits(_blurShape, blurNode, BlurSurfaceTable.material, NvBlurMaterial.regular)
    ..f32(_blurShape, blurNode, BlurSurfaceTable.intensity, 1.0)
    ..primarySlot(blurNode, 28);
  return b.tree();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('standard Flutter pack registers and renders all 10 visual component modules end-to-end', () async {
    final tableKeys = standardFlutterTablePainters().map((p) => p.tableKey).toList();
    expect(tableKeys, <Key64>[
      ImageTable.key,
      CanvasTable.key,
      SvgTable.key,
      ToggleTable.key,
      GaugeTable.key,
      ProgressTable.key,
      DateTextTable.key,
      ChartTable.key,
      TextInputTable.key,
    ]);
    final layerKeys = standardFlutterLayerPainters().map((p) => p.tableKey).toList();
    expect(layerKeys, <Key64>[BlurSurfaceTable.key]);
    final overlayKeys = standardFlutterOverlays().map((o) => o.tableKey).toList();
    expect(overlayKeys, <Key64>[TextInputTable.key]);

    final svgBytes = File('../../modules/svg/tests/fixtures/native_paint.svgpic').readAsBytesSync();
    final pngBytes = makeSolidPngBytes(14, 165, 233, width: 4, height: 4);
    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      1: (CanvasTable.drawListResourceKind, _solidRedDrawList()),
      2: (SvgTable.pictureResourceKind, svgBytes),
      3: (ChartTable.specResourceKind, _barChartSpecBytes()),
      4: (ImageTable.srcResourceKind, encodeImageBytes(pngBytes)),
    });

    final standard = createStandardFlutterScenePainter(nowEpochSeconds: () => 1000);
    final imagePainter = standard.tablePainters.whereType<NvImageTablePainter>().single;
    var imageDecoded = 0;
    imagePainter.repaint.addListener(() => imageDecoded++);

    // First pass triggers async PNG decode; wait for repaint notification, then paint final frame.
    await rasterizeWithContext(
      400,
      200,
      (pc) => standard.paintWithContext(pc, _allComponentsScene(), Offset.zero, resources: resources),
    );
    for (var i = 0; i < 50 && imageDecoded == 0; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 10));
    }
    expect(imageDecoded, 1, reason: 'inline PNG decoded and notified repaint');

    final px = await rasterizeWithContext(
      400,
      200,
      (pc) => standard.paintWithContext(pc, _allComponentsScene(), Offset.zero, resources: resources),
    );

    // 1. Canvas
    expect(pixelAt(px, 400, 25, 25), (255, 0, 0, 255), reason: 'canvas painted');
    // 2. SVG
    expect(pixelAt(px, 400, 75, 15).$4, greaterThan(0), reason: 'svg painted');
    // 3. Toggle (checked green track on left, white thumb on right)
    expect(pixelAt(px, 400, 190, 40), (34, 197, 94, 255), reason: 'toggle painted');
    expect(pixelAt(px, 400, 230, 40), (255, 255, 255, 255), reason: 'toggle thumb painted');
    // 4. Gauge (80% linear green fill)
    expect(pixelAt(px, 400, 290, 50), (16, 185, 129, 255), reason: 'gauge painted');
    // 5. Image (real inline PNG decoded and painted at 365..395, 10..40)
    expect(pixelAt(px, 400, 380, 25), (14, 165, 233, 255), reason: 'image painted decoded PNG pixels');
    // 6. Progress (60% blue fill)
    expect(pixelAt(px, 400, 30, 150), (37, 99, 235, 255), reason: 'progress painted');
    // 7. DateText (red date glyphs inside 110..210, 130..162)
    var redGlyphPixels = 0;
    for (var y = 130; y < 162; y++) {
      for (var x = 110; x < 210; x++) {
        final p = pixelAt(px, 400, x, y);
        if (p.$4 > 32 && p.$1 > 180 && p.$2 < 80) redGlyphPixels++;
      }
    }
    expect(redGlyphPixels, greaterThan(15), reason: 'date-text painted');
    // 8. Chart (non-bg series0 bars inside 220..320, 110..190)
    final s0 = NvChartPalette.defaultDark.colorRgba(NvChartColorSlot.series0);
    final s0r = s0 & 0xFF, s0g = (s0 >>> 8) & 0xFF, s0b = (s0 >>> 16) & 0xFF;
    var chartSeriesPixels = 0;
    for (var y = 110; y < 190; y++) {
      for (var x = 220; x < 320; x++) {
        final p = pixelAt(px, 400, x, y);
        if (p.$4 > 200 && (p.$1 - s0r).abs() <= 16 && (p.$2 - s0g).abs() <= 16 && (p.$3 - s0b).abs() <= 16) {
          chartSeriesPixels++;
        }
      }
    }
    expect(chartSeriesPixels, greaterThan(40), reason: 'chart painted non-bg series0 bars');
    // 9. Blur (seam at x=360, y=150 blends red & blue)
    final seam = pixelAt(px, 400, 360, 150);
    expect(seam.$1, greaterThan(30), reason: 'blur blended red channel: $seam');
    expect(seam.$3, greaterThan(30), reason: 'blur blended blue channel: $seam');

    // Bare backend NvScenePainter renders none of the 9 module capabilities.
    final bare = NvScenePainter();
    final emptyPx = await rasterizeWithContext(
      400,
      200,
      (pc) => bare.paintWithContext(pc, _allComponentsScene(), Offset.zero, resources: resources),
    );
    expect(pixelAt(emptyPx, 400, 25, 25).$4, 0);
    expect(pixelAt(emptyPx, 400, 190, 40).$4, 0);
    expect(pixelAt(emptyPx, 400, 290, 50).$4, 0);
    expect(pixelAt(emptyPx, 400, 380, 25).$4, 0, reason: 'bare painter does not paint image');
    expect(pixelAt(emptyPx, 400, 30, 150).$4, 0);
    expect(pixelAt(emptyPx, 400, 270, 150).$4, 0);
    expect(pixelAt(emptyPx, 400, 358, 150), (255, 0, 0, 255), reason: 'bare painter does not blur');
    expect(pixelAt(emptyPx, 400, 362, 150), (0, 0, 255, 255));
    standard.dispose();
    bare.dispose();
  });

  test('createStandardFlutterScenePainter asserts when both layerPainters and extraLayerPainters are passed', () {
    expect(
      () => createStandardFlutterScenePainter(
        layerPainters: <NvTableLayerPainter>[],
        extraLayerPainters: <NvTableLayerPainter>[NvBlurTableLayerPainter()],
      ),
      throwsAssertionError,
    );
  });

  testWidgets('standard Flutter pack wires live TextInput overlay editing, IME composition, and submit end-to-end',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 300, 100));
    final inp = b.node(const Rect.fromLTWH(10, 20, 200, 40), parent: root);
    b
      ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
      ..str(_textInputShape, inp, TextInputTable.value, '')
      ..str(_textInputShape, inp, TextInputTable.placeholder, 'Type here')
      ..optBits(_textInputShape, inp, TextInputTable.maxLength, 5)
      ..events(
        _textInputShape,
        inp,
        TextInputTable.eventsWord,
        TextInputTable.listenerCompositionStart | TextInputTable.listenerCompositionEnd,
      );
    final controller = _PackFakeController(b.build());
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 300,
          height: 100,
          child: NvCanvasView(
            controller: controller,
            tablePainters: standardFlutterTablePainters(),
            layerPainters: standardFlutterLayerPainters(),
            overlays: standardFlutterOverlays(),
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Type here'), findsOneWidget);
    await tester.tap(find.byType(EditableText));
    await tester.pump();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'abcdefg',
        selection: TextSelection.collapsed(offset: 7),
        composing: TextRange(start: 0, end: 7),
      ),
    );
    await tester.pump();
    expect(
      controller.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange),
      isEmpty,
    );
    expect(
      controller.dispatched.any((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventCompositionStart),
      isTrue,
    );

    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(tester.widget<EditableText>(find.byType(EditableText)).controller.text, 'abcde');
    expect(
      controller.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange).last.text,
      'abcde',
    );
    expect(
      controller.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSubmit).last.text,
      'abcde',
    );
  });
}

final class _PackFakeController extends ChangeNotifier implements NvCanvasController {
  _PackFakeController(this._scene);

  final SceneReader _scene;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  bool _disposed = false;
  int _focused = 0;

  @override
  bool get isDisposed => _disposed;
  @override
  bool get isPairConnected => true;
  @override
  bool get dispatchIsSynchronous => false;
  @override
  ValueListenable<int> get closeRequestTarget => _close;
  @override
  int get focusedNodeId => _focused;
  @override
  String? get defaultFontFamily => null;
  @override
  NvSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});
  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene));
  @override
  void dispatch(List<RuntimeEvent> events) => dispatched.addAll(events);
  @override
  void reportFocus(int nodeId, {required bool focused}) {
    _focused = focused ? nodeId : (_focused == nodeId ? 0 : _focused);
    dispatched.add(RuntimeEvent.focus(nodeId, focused: focused));
  }
  @override
  void setViewport(Size size, double devicePixelRatio) {}
  @override
  int? pressHit(Offset point) => 0;
  @override
  TopLayerPress topLayerPress(Offset point, int hit, [void Function(int nodeId)? dismiss]) =>
      (outcome: OverlayPress.none, target: 0, modalBarrier: false);
  @override
  void dispatchClose(List<int> nodeIds) {}
  @override
  void focusOnPress(int hit) {}
  @override
  int? hitTest(Offset point) => null;
  @override
  int? scrollableAt(Offset point) => null;
  @override
  Offset? scrollBy(int nodeId, Offset delta) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override
  void dispose() {
    _disposed = true;
    _close.dispose();
    super.dispose();
  }
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
