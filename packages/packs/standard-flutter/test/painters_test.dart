import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

final _imageShape = TableShape(ImageTable.key, ImageTable.words, !ImageTable.dense, ImageTable.defaults);
final _svgShape = TableShape(SvgTable.key, SvgTable.words, !SvgTable.dense, SvgTable.defaults);
final _canvasShape = TableShape(CanvasTable.key, CanvasTable.words, !CanvasTable.dense, CanvasTable.defaults);
final _shaderShape = TableShape(ShaderTable.key, ShaderTable.words, !ShaderTable.dense, ShaderTable.defaults);
final _glassShape =
    TableShape(GlassTable.key, GlassTable.words, !GlassTable.dense, GlassTable.defaults);
final _nativeComponentShape = TableShape(
  NativeComponentTable.key,
  NativeComponentTable.words,
  !NativeComponentTable.dense,
  NativeComponentTable.defaults,
);
final _toggleShape = TableShape(ToggleTable.key, ToggleTable.words, !ToggleTable.dense, ToggleTable.defaults);
final _gaugeShape = TableShape(GaugeTable.key, GaugeTable.words, !GaugeTable.dense, GaugeTable.defaults);
final _progressShape =
    TableShape(ProgressTable.key, ProgressTable.words, !ProgressTable.dense, ProgressTable.defaults);
final _dateTextShape =
    TableShape(DateTextTable.key, DateTextTable.words, !DateTextTable.dense, DateTextTable.defaults);
final _chartShape = TableShape(ChartTable.key, ChartTable.words, !ChartTable.dense, ChartTable.defaults);
final _textInputShape = TableShape(
  TextInputTable.key,
  TextInputTable.words,
  !TextInputTable.dense,
  TextInputTable.defaults,
);

Uint8List _canvasFillRectBytes(double w, double h, int rgba) {
  final out = Uint8List(7 * 4);
  final view = ByteData.sublistView(out);
  view
    ..setUint32(0, 1, Endian.little)
    ..setUint32(4, NvDrawOpcode.fillRect, Endian.little)
    ..setFloat32(8, 0.0, Endian.little)
    ..setFloat32(12, 0.0, Endian.little)
    ..setFloat32(16, w, Endian.little)
    ..setFloat32(20, h, Endian.little)
    ..setUint32(24, rgba, Endian.little);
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
  final root = b.node(const Rect.fromLTWH(0, 0, 400, 300));

  // Row 1 (y=0..100): svg (60..160), toggle (170..250), gauge (260..360), image (365..395)
  final svgNode = b.node(const Rect.fromLTWH(60, 0, 100, 100), parent: root);
  final toggleNode = b.node(const Rect.fromLTWH(170, 20, 80, 40), parent: root);
  final gaugeNode = b.node(const Rect.fromLTWH(260, 40, 100, 20), parent: root);
  final imageNode = b.node(const Rect.fromLTWH(365, 10, 30, 30), parent: root);

  // Row 2 (y=100..200): progress (0..100), date-text (110..210), chart (220..320)
  final progressNode = b.node(const Rect.fromLTWH(0, 140, 100, 20), parent: root);
  final dateNode = b.node(const Rect.fromLTWH(110, 130, 100, 32), parent: root);
  final chartNode = b.node(const Rect.fromLTWH(220, 110, 100, 80), parent: root);

  // Row 3 (y=200..300): canvas (10..90), shader (110..190), blur over red/blue split (210..350)
  final canvasNode = b.node(const Rect.fromLTWH(10, 210, 80, 80), parent: root);
  final shaderNode = b.node(const Rect.fromLTWH(110, 210, 80, 80), parent: root);
  final blurLeftBg = b.node(const Rect.fromLTWH(210, 210, 70, 80), parent: root);
  final blurRightBg = b.node(const Rect.fromLTWH(280, 210, 70, 80), parent: root);
  final blurNode = b.node(const Rect.fromLTWH(230, 220, 100, 60), parent: root);

  b
    ..pinSlot(_svgShape, 22)
    ..pinSlot(_toggleShape, 23)
    ..pinSlot(_gaugeShape, 24)
    ..pinSlot(_progressShape, 25)
    ..pinSlot(_dateTextShape, 26)
    ..pinSlot(_chartShape, 27)
    ..pinSlot(_imageShape, 29)
    ..pinSlot(_canvasShape, 30)
    ..pinSlot(_shaderShape, 31)
    ..pinSlot(_glassShape, 32)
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
    ..bits(_canvasShape, canvasNode, CanvasTable.drawList, 5)
    ..primarySlot(canvasNode, 30)
    ..bits(_shaderShape, shaderNode, ShaderTable.preset, NvShaderPreset.meshGradient)
    ..bits(_shaderShape, shaderNode, ShaderTable.uniforms, 6)
    ..bits(_shaderShape, shaderNode, ShaderTable.shaderFlags, NvShaderFlags.defaultFlags)
    ..primarySlot(shaderNode, 31)
    ..bits(visualShape, blurLeftBg, VisualTable.background, packRgba(255, 0, 0))
    ..bits(visualShape, blurRightBg, VisualTable.background, packRgba(0, 0, 255))
    ..bits(_glassShape, blurNode, GlassTable.variant, NvGlassVariant.regular)
    ..bits(_glassShape, blurNode, GlassTable.glassFlags, NvGlassPolicy.glassFlagInteractive)
    ..optBits(_glassShape, blurNode, GlassTable.tint, packRgba(0, 255, 0, 128))
    ..primarySlot(blurNode, 32);
  return b.tree();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('standard Flutter pack registers and renders all 8 Wave 1 visual component modules end-to-end', () async {
    final tableKeys = standardFlutterTablePainters().map((p) => p.tableKey).toList();
    expect(tableKeys, <Key64>[
      ImageTable.key,
      SvgTable.key,
      CanvasTable.key,
      ShaderTable.key,
      NvParticlesTablePainter().tableKey,
      NvLottieTablePainter().tableKey,
      ToggleTable.key,
      GaugeTable.key,
      ProgressTable.key,
      DateTextTable.key,
      ChartTable.key,
      TextInputTable.key,
      ButtonTable.key,
      CheckboxTable.key,
      SliderTable.key,
      SelectTable.key,
      DatePickerTable.key,
      SegmentedControlTable.key,
      ColorPickerTable.key,
      TimePickerTable.key,
      StepperTable.key,
    ]);
    final layerKeys = standardFlutterLayerPainters().map((p) => p.tableKey).toList();
    expect(layerKeys, <Key64>[GlassTable.key]);
    final overlayKeys = standardFlutterOverlays().map((o) => o.tableKey).toList();
    expect(overlayKeys, <Key64>[
      TextInputTable.key,
      ButtonTable.key,
      PressableTable.key,
      ToggleTable.key,
      ProgressTable.key,
      CheckboxTable.key,
      SliderTable.key,
      SelectTable.key,
      DatePickerTable.key,
      SegmentedControlTable.key,
      ColorPickerTable.key,
      TimePickerTable.key,
      StepperTable.key,
      NativeComponentTable.key,
    ]);
    final hostedOverlayKeys = standardFlutterOverlays(
      webViewHost: NvWebViewHost(),
      videoHost: NvVideoHost(),
    ).map((o) => o.tableKey).toList();
    expect(hostedOverlayKeys, containsAll(<Key64>[WebViewTable.key, VideoPlayerTable.key]));

    final svgBytes = File('../../modules/svg/tests/fixtures/native_paint.svgpic').readAsBytesSync();
    final pngBytes = makeSolidPngBytes(14, 165, 233, width: 4, height: 4);
    final shaderUniforms = encodeShaderUniforms(<String, NvShaderUniformValue>{
      'uColorA': NvShaderColor.rgba(234, 88, 12),
      'uColorB': NvShaderColor.rgba(234, 88, 12),
      'uColorC': NvShaderColor.rgba(234, 88, 12),
      'uColorD': NvShaderColor.rgba(234, 88, 12),
    })!;
    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      2: (SvgTable.pictureResourceKind, svgBytes),
      3: (ChartTable.specResourceKind, _barChartSpecBytes()),
      4: (ImageTable.srcResourceKind, encodeImageBytes(pngBytes)),
      5: (CanvasTable.drawListResourceKind, _canvasFillRectBytes(80, 80, packRgba(168, 85, 247))),
      6: (ShaderTable.uniformsResourceKind, shaderUniforms),
    });

    final standard = createStandardFlutterScenePainter(nowEpochSeconds: () => 1000);
    final imagePainter = standard.tablePainters.whereType<NvImageTablePainter>().single;
    final shaderPainter = standard.tablePainters.whereType<NvShaderTablePainter>().single;
    var imageDecoded = 0;
    imagePainter.repaint.addListener(() => imageDecoded++);

    // First pass triggers async PNG decode and shader ui.Image rasterization; wait for both, then paint final frame.
    await rasterizeWithContext(
      400,
      300,
      (pc) => standard.paintWithContext(pc, _allComponentsScene(), Offset.zero, resources: resources),
    );
    for (var i = 0; i < 50 && imageDecoded == 0; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 10));
    }
    expect(imageDecoded, 1, reason: 'inline PNG decoded and notified repaint');
    await shaderPainter.imageCache.drainPending();

    final px = await rasterizeWithContext(
      400,
      300,
      (pc) => standard.paintWithContext(pc, _allComponentsScene(), Offset.zero, resources: resources),
    );

    // 1. SVG
    expect(pixelAt(px, 400, 75, 15).$4, greaterThan(0), reason: 'svg painted');
    // 2. Toggle (checked green track on left, white thumb on right)
    expect(pixelAt(px, 400, 190, 40), (34, 197, 94, 255), reason: 'toggle painted');
    expect(pixelAt(px, 400, 230, 40), (255, 255, 255, 255), reason: 'toggle thumb painted');
    // 3. Gauge (80% linear green fill)
    expect(pixelAt(px, 400, 290, 50), (16, 185, 129, 255), reason: 'gauge painted');
    // 4. Image (real inline PNG decoded and painted at 365..395, 10..40)
    expect(pixelAt(px, 400, 380, 25), (14, 165, 233, 255), reason: 'image painted decoded PNG pixels');
    // 5. Progress (60% blue fill)
    expect(pixelAt(px, 400, 30, 150), (37, 99, 235, 255), reason: 'progress painted');
    // 6. DateText (red date glyphs inside 110..210, 130..162)
    var redGlyphPixels = 0;
    for (var y = 130; y < 162; y++) {
      for (var x = 110; x < 210; x++) {
        final p = pixelAt(px, 400, x, y);
        if (p.$4 > 32 && p.$1 > 180 && p.$2 < 80) redGlyphPixels++;
      }
    }
    expect(redGlyphPixels, greaterThan(15), reason: 'date-text painted');
    // 7. Chart (non-bg series0 bars inside 220..320, 110..190)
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
    // 8. Canvas (solid purple draw-list rect at 10..90, 210..290)
    expect(pixelAt(px, 400, 50, 250), (168, 85, 247, 255), reason: 'canvas painted draw-list fillRect');
    // 9. Shader (mesh gradient with solid orange uniform override at 110..190, 210..290)
    expect(pixelAt(px, 400, 150, 250), (234, 88, 12, 255), reason: 'shader painted cached mesh gradient');
    // 10. Blur (blends red/blue backdrop seam at x=280 and applies green tint strictly inside 230..330, 220..280)
    expect(pixelAt(px, 400, 215, 215), (255, 0, 0, 255), reason: 'outside blur stays sharp red');
    expect(pixelAt(px, 400, 345, 215), (0, 0, 255, 255), reason: 'outside blur stays sharp blue');
    final blurSeam = pixelAt(px, 400, 280, 250);
    expect(blurSeam.$1, greaterThan(30), reason: 'red bled into blurred seam: $blurSeam');
    expect(blurSeam.$2, greaterThan(80), reason: 'green tint applied over blurred seam: $blurSeam');
    expect(blurSeam.$3, greaterThan(30), reason: 'blue bled into blurred seam: $blurSeam');

    // Bare backend NvScenePainter renders none of the module capabilities.
    final bare = NvScenePainter();
    final emptyPx = await rasterizeWithContext(
      400,
      300,
      (pc) => bare.paintWithContext(pc, _allComponentsScene(), Offset.zero, resources: resources),
    );
    expect(pixelAt(emptyPx, 400, 190, 40).$4, 0);
    expect(pixelAt(emptyPx, 400, 290, 50).$4, 0);
    expect(pixelAt(emptyPx, 400, 380, 25).$4, 0, reason: 'bare painter does not paint image');
    expect(pixelAt(emptyPx, 400, 30, 150).$4, 0);
    expect(pixelAt(emptyPx, 400, 270, 150).$4, 0);
    expect(pixelAt(emptyPx, 400, 50, 250).$4, 0, reason: 'bare painter does not paint canvas');
    expect(pixelAt(emptyPx, 400, 150, 250).$4, 0, reason: 'bare painter does not paint shader');
    expect(pixelAt(emptyPx, 400, 278, 250), (255, 0, 0, 255), reason: 'bare painter does not blur or tint left seam');
    expect(pixelAt(emptyPx, 400, 282, 250), (0, 0, 255, 255), reason: 'bare painter does not blur or tint right seam');
    standard.dispose();
    bare.dispose();
  });

  test('createStandardFlutterScenePainter asserts when both layerPainters and extraLayerPainters are passed', () {
    expect(
      () => createStandardFlutterScenePainter(
        layerPainters: <NvTableLayerPainter>[],
        extraLayerPainters: <NvTableLayerPainter>[_NoopLayerPainter()],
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

  testWidgets('standard Flutter pack mounts registered native-component overlay end-to-end', (tester) async {
    const compName = 'PackProbeComponent';
    nvNativeComponents.register(compName, (context, props, emit) => const Text('NativeProbeMounted'));
    addTearDown(() => nvNativeComponents.unregister(compName));

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 240, 80));
    final nc = b.node(const Rect.fromLTWH(10, 10, 200, 50), parent: root);
    b
      ..str(_nativeComponentShape, nc, NativeComponentTable.component, compName)
      ..bits(_nativeComponentShape, nc, NativeComponentTable.props, 0);
    final controller = _PackFakeController(b.build());
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 240,
          height: 80,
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
    expect(find.text('NativeProbeMounted'), findsOneWidget);
  });
}

final class _NoopLayerPainter implements NvTableLayerPainter {
  @override
  Key64 get tableKey => Key64.of('nv.test.noop_layer');

  @override
  Listenable? get repaint => null;

  @override
  void paintLayer(
    PaintingContext context,
    NvPaintContext ctx,
    TableReader table,
    int row,
    int index,
    Rect rect,
    double radius,
  ) {}
}

final class _PackFakeController extends ChangeNotifier implements NvCanvasController {
  _PackFakeController(this._scene);

  final SceneReader _scene;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;

  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => false;
  @override
  bool get isPairConnected => true;
  @override
  bool get dispatchIsSynchronous => false;
  @override
  ValueListenable<int> get closeRequestTarget => _close;
  @override
  final ValueNotifier<bool> interceptsBack = ValueNotifier<bool>(false);
  @override
  ValueListenable<int> get focusedNode => _focused;
  @override
  int get focusedNodeId => _focused.value;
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
    _focused.value = focused ? nodeId : (_focused.value == nodeId ? 0 : _focused.value);
    dispatched.add(RuntimeEvent.focus(nodeId, focused: focused));
  }
  @override
  void setViewport(Size size, double devicePixelRatio) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) {}
  @override
  int? pressHit(Offset point) => 0;
  @override
  void focusOnPress(int hit) {}
  @override
  int? scrollableAt(Offset point) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override
  bool forwardKey(String key, String code, {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) => false;
  @override
  void dispose() {
    _disposed = true;
    _close.dispose();
    _focused.dispose();
    super.dispose();
  }
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
