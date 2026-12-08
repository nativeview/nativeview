/// Pure-Dart [NvCanvasController] and flat `nv.text_input` [SceneReader] builder driving
/// [NvCanvasView] + [NvTextInputFlutterOverlay] + [NvTextInputTablePainter] without loading a
/// native dynamic library.
library;

import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_text_input_flutter/nativeview_text_input_flutter.dart';

import 'state.dart';

/// Node id of the root container (slot index `1`, generation `0`).
const int kShowcaseRootNodeId = 1;

/// Node id of the live `nv.text_input` field (slot index `2`, generation `0`).
const int kShowcaseInputNodeId = 2;

/// Resource id for `nv.res.text_input_spans`.
const int kShowcaseSpansResId = 600;

/// In-memory [NvSceneResources] backing `nv.res.text_input_spans` payloads.
final class InMemorySpansResources implements NvSceneResources {
  Uint8List? _spansBytes;

  @override
  final ResourceVersions versions = ResourceVersions();

  void setSpansBytes(Uint8List? bytes) {
    _spansBytes = bytes;
  }

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    if (resourceId == kShowcaseSpansResId && expectedKind == TextInputTable.spansResourceKind) {
      return _spansBytes;
    }
    return null;
  }
}

/// Builds a [SceneReader] carrying `nv.visual`, `nv.text_style`, and `nv.text_input` for [state].
SceneReader buildTextInputScene(
  TextInputShowcaseState state,
  Size viewportSize, {
  required int frameId,
  required bool spansDirty,
  required int spansResourceId,
}) {
  const schema = Key64(0x1234, 0x5678);
  final width = math.max(
    120.0,
    (viewportSize.width.isFinite && viewportSize.width > 0) ? viewportSize.width : 480.0,
  );
  final fieldHeight = state.effectiveMultiline ? 116.0 : 44.0;
  final height = math.max(
    fieldHeight,
    (viewportSize.height.isFinite && viewportSize.height > 0) ? viewportSize.height : fieldHeight,
  );

  // Nodes: 0 = null sentinel, 1 = root backdrop, 2 = nv.text_input field.
  const cap = 3;
  final rows = Uint32List(cap * nodeRowWords);
  final rects = Float32List(cap * layoutRectFloats);

  // Slot 0 = Visual, Slot 1 = TextStyle, Slot 2 = TextInput.
  rows[1 * nodeRowWords + 0] = (1 << 0) | (1 << 1);
  rows[1 * nodeRowWords + 4] = 0;
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 1;
  rows[1 * nodeRowWords + 7] = ((primarySlotNone & 0xFF) << 8) | (1 << 24);
  rects.setAll(1 * layoutRectFloats, <double>[0.0, 0.0, width, height]);

  rows[2 * nodeRowWords + 0] = (1 << 0) | (1 << 1) | (1 << 2);
  rows[2 * nodeRowWords + 4] = kShowcaseRootNodeId;
  rows[2 * nodeRowWords + 5] = 1;
  rows[2 * nodeRowWords + 6] = 0;
  rows[2 * nodeRowWords + 7] = ((2 & 0xFF) << 8) | (1 << 24);
  rects.setAll(2 * layoutRectFloats, <double>[0.0, 0.0, width, fieldHeight]);

  // Text slab: value followed by placeholder.
  final valueBytes = utf8.encode(state.value);
  final placeholderBytes = utf8.encode(state.placeholder);
  final slab = Uint8List(valueBytes.length + placeholderBytes.length)
    ..setAll(0, valueBytes)
    ..setAll(valueBytes.length, placeholderBytes);

  // Visual rows: light card background with rounded border so dark/styled ink is high-contrast.
  final rootVisual = Uint32List.fromList(VisualTable.defaults);
  _writeBits(rootVisual, VisualTable.background, _rgba(248, 250, 252));

  final fieldVisual = Uint32List.fromList(VisualTable.defaults);
  _writeBits(fieldVisual, VisualTable.background, _rgba(255, 255, 255));
  _writeF32(fieldVisual, VisualTable.borderRadius, 8.0);
  _writeF32(fieldVisual, VisualTable.borderWidth, 1.0);
  _writeBits(fieldVisual, VisualTable.borderColor, _rgba(148, 163, 184));

  final visualTable = !VisualTable.dense
      ? TableReader.sparse(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rows: ByteData.sublistView(Uint32List.fromList(<int>[...rootVisual, ...fieldVisual])),
          owners: const <int>[1, 2],
        )
      : TableReader(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...VisualTable.defaults, ...rootVisual, ...fieldVisual]),
          ),
        );

  final textStyleRow = Uint32List.fromList(TypographyTable.defaults);
  _writeF32(textStyleRow, TypographyTable.fontSize, 15.0);
  _writeBits(textStyleRow, TypographyTable.color, _rgba(15, 23, 42));
  if (TypographyTable.fontSize.explicitBit != 0xFF) {
    textStyleRow[0] |= 1 << TypographyTable.fontSize.explicitBit;
  }
  if (TypographyTable.color.explicitBit != 0xFF) {
    textStyleRow[0] |= 1 << TypographyTable.color.explicitBit;
  }

  final textStyleTable = !TypographyTable.dense
      ? TableReader.sparse(
          key: TypographyTable.key,
          slot: 1,
          words: TypographyTable.words,
          rows: ByteData.sublistView(Uint32List.fromList(<int>[...textStyleRow, ...textStyleRow])),
          owners: const <int>[1, 2],
        )
      : TableReader(
          key: TypographyTable.key,
          slot: 1,
          words: TypographyTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...TypographyTable.defaults, ...textStyleRow, ...textStyleRow]),
          ),
        );

  final tiRow = Uint32List.fromList(TextInputTable.defaults);
  tiRow[TextInputTable.eventsWord] = TextInputTable.listenerChange | TextInputTable.listenerSubmit;
  _writeStr(tiRow, TextInputTable.value, 0, valueBytes.length);
  _writeStr(tiRow, TextInputTable.placeholder, valueBytes.length, placeholderBytes.length);
  _writeBits(tiRow, TextInputTable.multiline, state.multiline ? 1 : 0);
  _writeBits(tiRow, TextInputTable.secure, state.secure ? 1 : 0);
  _writeBits(tiRow, TextInputTable.readOnly, state.readOnly ? 1 : 0);
  _writeBits(tiRow, TextInputTable.inputKind, state.inputKind);
  _writeBits(tiRow, TextInputTable.inputMode, state.inputMode);
  if (state.autofill != null) {
    _writeBits(tiRow, TextInputTable.autofill, state.autofill! + 1);
  }
  _writeBits(tiRow, TextInputTable.valueGen, state.valueGen);
  _writeBits(tiRow, TextInputTable.spans, spansResourceId);

  final textInputTable = TableReader.sparse(
    key: TextInputTable.key,
    slot: 2,
    words: TextInputTable.words,
    rows: ByteData.sublistView(tiRow),
    owners: const <int>[2],
  );

  return SceneReader(
    expectedSchema: schema,
    schemaHash: schema,
    frameId: Key64(frameId, 0),
    sceneEpoch: 1,
    dirtyResources: spansDirty ? Uint32List.fromList(const <int>[kShowcaseSpansResId]) : Uint32List(0),
    nodeCapacity: cap,
    rows: rows,
    rects: rects,
    textSlab: slab,
    childrenSlab: Uint32List.fromList(const <int>[2]),
    dirtyIndices: Uint32List(0),
    removedIds: Uint32List(0),
    tables: <TableReader>[visualTable, textStyleTable, textInputTable],
    scrollOffsets: Uint32List(0),
    facts: sceneFactEntries(
      topLayerStates: Uint8List(cap),
      boxKinds: Uint8List(cap),
      layoutDirection: Uint8List(cap),
      closeTarget: 0,
      topmostModal: 0,
    ),
  );
}

/// Interactive pure-Dart [NvCanvasController] backing [NvCanvasView] + [NvTextInputFlutterOverlay].
final class ShowcaseCanvasController extends ChangeNotifier implements NvCanvasController {
  ShowcaseCanvasController(this.state, {VoidCallback? onTelemetryChanged})
      : _onTelemetryChanged = onTelemetryChanged {
    _publish(spansDirty: true);
  }

  final TextInputShowcaseState state;
  final VoidCallback? _onTelemetryChanged;
  final InMemorySpansResources _resources = InMemorySpansResources();
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);

  Size _viewport = const Size(520.0, 132.0);
  int _frameId = 0;
  late SceneReader _scene;
  bool _disposed = false;

  SceneReader get currentScene => _scene;

  void syncFromState() {
    _publish(spansDirty: true);
  }

  void _rebuildScene({required bool spansDirty}) {
    var spansResId = 0;
    if (state.enableSpans) {
      final spans = buildShowcaseSpans(state.value);
      if (spans.isNotEmpty) {
        _resources.setSpansBytes(encodeTextInputSpans(spans));
        spansResId = kShowcaseSpansResId;
      } else {
        _resources.setSpansBytes(null);
      }
    } else {
      _resources.setSpansBytes(null);
    }
    _frameId++;
    _scene = buildTextInputScene(
      state,
      _viewport,
      frameId: _frameId,
      spansDirty: spansDirty,
      spansResourceId: spansResId,
    );
    _closeTarget.value = _scene.facts.closeTarget;
  }

  void _publish({required bool spansDirty}) {
    _rebuildScene(spansDirty: spansDirty);
    notifyListeners();
  }

  @override
  RuntimeSession get session =>
      throw UnimplementedError('ShowcaseCanvasController runs without a native RuntimeSession');

  @override
  ValueChanged<RuntimeEvent>? onEvent;

  @override
  ValueChanged<RuntimeEvent>? onAppEvent;

  @override
  Exception? lastError;

  @override
  int get lastTickDemand => nvTickDemandIdle;

  @override
  bool get hasDeferredTickTimer => false;

  @override
  double get lastFrameDelta => 0;

  @override
  int get frameCount => _frameId;

  @override
  bool get isDisposed => _disposed;

  @override
  bool get isAbsorbingFrame => false;

  @override
  bool get isPairConnected => false;

  @override
  bool get dispatchIsSynchronous => true;

  @override
  ValueListenable<int> get closeRequestTarget => _closeTarget;

  @override
  ValueListenable<int> get focusedNode => _focused;

  @override
  int get focusedNodeId => _focused.value;

  @override
  String? get defaultFontFamily => null;

  @override
  NvSceneResources get resources => _resources;

  @override
  void attachApp(ffi.DynamicLibrary app, {String symbol = 'nv_get_interface'}) {}

  @override
  void detachApp() {}

  @override
  void pair(String uri, {String token = ''}) {}

  @override
  void unpair() {}

  @override
  void submitFrame(Uint8List nv02) {}

  @override
  bool setProps(Map<String, Object?> props) => false;

  @override
  void restoreState(Uint8List state) {}

  @override
  bool applyHotPatch(Uint8List patch) => false;

  @override
  void sendCommand(String name, [Map<String, Object?> args = const <String, Object?>{}]) {}

  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene, resources: _resources));

  @override
  void dispatch(List<RuntimeEvent> events) {
    if (_disposed || events.isEmpty) return;
    var changed = false;
    final listener = onEvent;
    for (final ev in events) {
      listener?.call(ev);
      if (ev.table != TextInputTable.key || ev.nodeId != kShowcaseInputNodeId) continue;
      if (ev.event == TextInputTable.eventChange) {
        state.changeCount++;
        state.value = ev.text;
        changed = true;
      } else if (ev.event == TextInputTable.eventSubmit) {
        state.submitCount++;
        state.lastSubmitted = ev.text;
        changed = true;
      }
    }
    if (changed) {
      _publish(spansDirty: true);
      _onTelemetryChanged?.call();
    }
  }

  @override
  int dispatchPointer(RuntimeEvent sample) {
    if (_disposed) return 0;
    onEvent?.call(sample);
    return 0;
  }

  @override
  bool dispatchWheel(int nodeId, Offset delta, {int timestampUs = 0}) => false;

  @override
  void applyTickDemand(int demand, int nextTickMs) {}

  @override
  void scheduleTick() {}

  @override
  MemoryTrimReport? notifyMemoryPressure(NvMemoryPressureLevel level) => null;

  /// Pure-Dart showcase controller has no native runtime session for leaf measurers.
  bool syncOverlayLeafMeasurers(Iterable<NvTableOverlay<NvOverlayNodeSnapshot>>? overlays) => false;

  @override
  bool tick([double dtSeconds = 0]) => false;

  @override
  void reportFocus(int nodeId, {required bool focused}) {
    if (_disposed) return;
    if (focused) {
      _focused.value = nodeId;
    } else if (_focused.value == nodeId) {
      _focused.value = 0;
    }
  }

  @override
  void setViewport(Size size, double devicePixelRatio) {
    if (!_disposed && size.width > 0 && size.height > 0 && size != _viewport) {
      _viewport = size;
      _rebuildScene(spansDirty: false);
    }
  }

  @override
  void setGestureSettings({required double touchSlop}) {}

  @override
  void setReducedMotion(bool reduced) {}

  @override
  int? pressHit(Offset point) => kShowcaseInputNodeId;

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
  bool forwardKey(
    String key,
    String code, {
    required bool down,
    int modifiers = 0,
    bool composing = false,
    int keyCode = 0,
  }) =>
      false;

  @override
  bool traverseFocus({
    required bool reverse,
    int flags = nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView,
  }) {
    if (_disposed) return false;
    if (_focused.value == 0) {
      _focused.value = kShowcaseInputNodeId;
      return true;
    }
    if ((flags & nvFocusTraverseNoWrap) != 0) {
      _focused.value = 0;
      return false;
    }
    _focused.value = kShowcaseInputNodeId;
    return true;
  }

  @override
  void dispose() {
    _disposed = true;
    _closeTarget.dispose();
    _focused.dispose();
    super.dispose();
  }
}

int _rgba(int r, int g, int b, [int a = 255]) =>
    ((r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24)) & 0xFFFFFFFF;

void _writeBits(Uint32List row, FieldSpec f, int value) {
  final mask = f.bits >= 32 ? 0xFFFFFFFF : ((1 << f.bits) - 1) << f.shift;
  row[f.word] = (row[f.word] & ~mask & 0xFFFFFFFF) | ((value << f.shift) & mask);
}

void _writeF32(Uint32List row, FieldSpec f, double value) {
  final bits = (ByteData(4)..setFloat32(0, value, Endian.little)).getUint32(0, Endian.little);
  _writeBits(row, f, bits);
}

void _writeStr(Uint32List row, FieldSpec f, int offset, int length) {
  row[f.word] = offset & 0xFFFFFFFF;
  row[f.word + 1] = length & 0xFFFFFFFF;
}
