/// Pure-Dart [NvCanvasController] and flat `nv.native_component` [SceneReader] builder driving
/// [NvCanvasView] + [NvNativeComponentFlutterOverlay] without loading a native dynamic library.
library;

import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_native_component_flutter/nativeview_native_component_flutter.dart';

import 'codec.dart';
import 'state.dart';

/// Node id of the root container (slot index `1`, generation `0`).
const int kRootNodeId = 1;

/// Node id of the registered `RatingCard` `nv.native_component` node (slot index `2`).
const int kRatingCardNodeId = 2;

/// Node id of the secondary `nv.native_component` node (`LegacyUnregisteredBanner` / `StatusBanner`).
const int kSecondaryNodeId = 3;

/// Default stage height accommodating both `nv.native_component` overlay nodes cleanly.
const double kShowcaseStageHeight = 272.0;

/// Resource id for `RatingCard`'s encoded `NvBinValue` props payload.
const int kRatingCardPropsResId = 100;

/// Resource id for the secondary banner's encoded `NvBinValue` props payload.
const int kSecondaryPropsResId = 101;

/// In-memory [NvSceneResources] backing `NativeComponentTable.propsResourceKind` payloads.
final class InMemoryNativeComponentResources implements NvSceneResources {
  final Map<int, Uint8List> _payloads = <int, Uint8List>{};

  @override
  final ResourceVersions versions = ResourceVersions();

  void setPropsPayload(int resourceId, Uint8List bytes) {
    _payloads[resourceId] = bytes;
  }

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    if (expectedKind != NativeComponentTable.propsResourceKind) {
      return null;
    }
    return _payloads[resourceId];
  }
}

/// Geometry of the two `nv.native_component` nodes laid out in the showcase scene.
final class ShowcaseSceneLayout {
  const ShowcaseSceneLayout({
    required this.viewport,
    required this.ratingCardRect,
    required this.secondaryRect,
  });

  final Size viewport;
  final Rect ratingCardRect;
  final Rect secondaryRect;

  factory ShowcaseSceneLayout.forViewport(Size viewportSize) {
    final width = math.max(
      320.0,
      (viewportSize.width.isFinite && viewportSize.width > 0) ? viewportSize.width : 640.0,
    );
    final height = math.max(
      kShowcaseStageHeight,
      (viewportSize.height.isFinite && viewportSize.height > 0)
          ? viewportSize.height
          : kShowcaseStageHeight,
    );
    const pad = 12.0;
    final innerWidth = math.max(240.0, width - pad * 2);
    return ShowcaseSceneLayout(
      viewport: Size(width, height),
      ratingCardRect: Rect.fromLTWH(pad, pad, innerWidth, 168.0),
      secondaryRect: Rect.fromLTWH(pad, 192.0, innerWidth, 68.0),
    );
  }
}

/// Builds a [SceneReader] carrying `nv.visual`, `nv.typography`, and `nv.native_component` for
/// [state], mounting both [kRatingCardComponent] and [state.secondaryComponentName].
SceneReader buildShowcaseScene(
  ShowcaseState state,
  ShowcaseSceneLayout layout, {
  required int frameId,
  required int ratingPropsResId,
  required int secondaryPropsResId,
  bool propsDirty = true,
}) {
  const schema = Key64(0x1234, 0x5678);

  // Nodes: 0 = null sentinel, 1 = root backdrop, 2 = RatingCard, 3 = secondary banner.
  const cap = 4;
  final rows = Uint32List(cap * nodeRowWords);
  final rects = Float32List(cap * layoutRectFloats);

  // Slot 0 = Visual, Slot 1 = Typography, Slot 2 = NativeComponent.
  rows[1 * nodeRowWords + 0] = (1 << 0) | (1 << 1);
  rows[1 * nodeRowWords + 4] = 0;
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 2;
  rows[1 * nodeRowWords + 7] = ((primarySlotNone & 0xFF) << 8) | (1 << 24);
  rects.setAll(1 * layoutRectFloats, <double>[0.0, 0.0, layout.viewport.width, layout.viewport.height]);

  rows[2 * nodeRowWords + 0] = (1 << 0) | (1 << 1) | (1 << 2);
  rows[2 * nodeRowWords + 4] = kRootNodeId;
  rows[2 * nodeRowWords + 5] = 0;
  rows[2 * nodeRowWords + 6] = 0;
  rows[2 * nodeRowWords + 7] = ((2 & 0xFF) << 8) | (1 << 24);
  rects.setAll(2 * layoutRectFloats, <double>[
    layout.ratingCardRect.left,
    layout.ratingCardRect.top,
    layout.ratingCardRect.width,
    layout.ratingCardRect.height,
  ]);

  rows[3 * nodeRowWords + 0] = (1 << 0) | (1 << 1) | (1 << 2);
  rows[3 * nodeRowWords + 4] = kRootNodeId;
  rows[3 * nodeRowWords + 5] = 0;
  rows[3 * nodeRowWords + 6] = 0;
  rows[3 * nodeRowWords + 7] = ((2 & 0xFF) << 8) | (1 << 24);
  rects.setAll(3 * layoutRectFloats, <double>[
    layout.secondaryRect.left,
    layout.secondaryRect.top,
    layout.secondaryRect.width,
    layout.secondaryRect.height,
  ]);

  final ratingNameBytes = utf8.encode(kRatingCardComponent);
  final secondaryNameBytes = utf8.encode(state.secondaryComponentName);
  final textSlab = Uint8List(ratingNameBytes.length + secondaryNameBytes.length)
    ..setAll(0, ratingNameBytes)
    ..setAll(ratingNameBytes.length, secondaryNameBytes);

  final rootVisual = Uint32List.fromList(VisualTable.defaults);
  _writeBits(rootVisual, VisualTable.background, _rgba(15, 23, 42));
  _writeF32(rootVisual, VisualTable.borderRadius, 12.0);
  _writeF32(rootVisual, VisualTable.borderWidth, 1.0);
  _writeBits(rootVisual, VisualTable.borderColor, _rgba(51, 65, 85));

  final slotVisual = Uint32List.fromList(VisualTable.defaults);
  _writeF32(slotVisual, VisualTable.borderRadius, 10.0);

  final visualTable = !VisualTable.dense
      ? TableReader.sparse(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...rootVisual, ...slotVisual, ...slotVisual]),
          ),
          owners: const <int>[1, 2, 3],
        )
      : TableReader(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(
              <int>[...VisualTable.defaults, ...rootVisual, ...slotVisual, ...slotVisual],
            ),
          ),
        );

  final typoRow = Uint32List.fromList(TypographyTable.defaults);
  _writeF32(typoRow, TypographyTable.fontSize, 14.0);
  _writeBits(typoRow, TypographyTable.color, _rgba(241, 245, 249));
  if (TypographyTable.fontSize.explicitBit != 0xFF) {
    typoRow[0] |= 1 << TypographyTable.fontSize.explicitBit;
  }
  if (TypographyTable.color.explicitBit != 0xFF) {
    typoRow[0] |= 1 << TypographyTable.color.explicitBit;
  }

  final typographyTable = !TypographyTable.dense
      ? TableReader.sparse(
          key: TypographyTable.key,
          slot: 1,
          words: TypographyTable.words,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...typoRow, ...typoRow, ...typoRow]),
          ),
          owners: const <int>[1, 2, 3],
        )
      : TableReader(
          key: TypographyTable.key,
          slot: 1,
          words: TypographyTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...TypographyTable.defaults, ...typoRow, ...typoRow, ...typoRow]),
          ),
        );

  final ratingRow = Uint32List.fromList(NativeComponentTable.defaults);
  _writeStr(ratingRow, NativeComponentTable.component, 0, ratingNameBytes.length);
  _writeBits(ratingRow, NativeComponentTable.props, ratingPropsResId);

  final secondaryRow = Uint32List.fromList(NativeComponentTable.defaults);
  _writeStr(
    secondaryRow,
    NativeComponentTable.component,
    ratingNameBytes.length,
    secondaryNameBytes.length,
  );
  _writeBits(secondaryRow, NativeComponentTable.props, secondaryPropsResId);

  final nativeComponentTable = TableReader.sparse(
    key: NativeComponentTable.key,
    slot: 2,
    words: NativeComponentTable.words,
    rows: ByteData.sublistView(Uint32List.fromList(<int>[...ratingRow, ...secondaryRow])),
    owners: const <int>[2, 3],
  );

  return SceneReader(
    expectedSchema: schema,
    schemaHash: schema,
    frameId: Key64(frameId, 0),
    sceneEpoch: 1,
    dirtyResources: propsDirty
        ? Uint32List.fromList(<int>[ratingPropsResId, secondaryPropsResId])
        : Uint32List(0),
    nodeCapacity: cap,
    rows: rows,
    rects: rects,
    textSlab: textSlab,
    childrenSlab: Uint32List.fromList(const <int>[2, 3]),
    dirtyIndices: Uint32List(0),
    removedIds: Uint32List(0),
    tables: <TableReader>[visualTable, typographyTable, nativeComponentTable],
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

/// Interactive pure-Dart [NvCanvasController] backing [NvCanvasView] +
/// [NvNativeComponentFlutterOverlay].
final class ShowcaseCanvasController extends ChangeNotifier implements NvCanvasController {
  ShowcaseCanvasController(this.state, {VoidCallback? onStateChanged})
      : _onStateChanged = onStateChanged {
    _publish(propsDirty: true);
  }

  final ShowcaseState state;
  final VoidCallback? _onStateChanged;
  final InMemoryNativeComponentResources _resources = InMemoryNativeComponentResources();
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);

  /// Every [RuntimeEvent] received via [dispatch] (useful for host verification and tests).
  final List<RuntimeEvent> dispatchedEvents = <RuntimeEvent>[];

  ShowcaseSceneLayout _layout = ShowcaseSceneLayout.forViewport(
    const Size(640.0, kShowcaseStageHeight),
  );
  int _frameId = 0;
  late SceneReader _scene;
  bool _disposed = false;

  /// Exposes [ChangeNotifier.hasListeners] for lifecycle teardown verification.
  bool get hasActiveListeners => hasListeners;

  SceneReader get currentScene => _scene;

  void syncFromState() {
    if (_disposed) return;
    _publish(propsDirty: true);
  }

  void _rebuildScene({required bool propsDirty}) {
    _resources.setPropsPayload(
      kRatingCardPropsResId,
      encodeRatingCardPropsWords(state.toRatingCardProps()),
    );
    _resources.setPropsPayload(
      kSecondaryPropsResId,
      encodeBannerPropsWords(
        reason: state.secondaryComponentName == kStatusBannerComponent
            ? 'registered-swap'
            : 'fallback-demo',
        label: 'Secondary component slot (${state.secondaryComponentName})',
      ),
    );
    _frameId++;
    _scene = buildShowcaseScene(
      state,
      _layout,
      frameId: _frameId,
      ratingPropsResId: kRatingCardPropsResId,
      secondaryPropsResId: kSecondaryPropsResId,
      propsDirty: propsDirty,
    );
    _closeTarget.value = _scene.facts.closeTarget;
  }

  void _publish({required bool propsDirty}) {
    _rebuildScene(propsDirty: propsDirty);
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
      dispatchedEvents.add(ev);
      listener?.call(ev);
      if (ev.table != nvTableCustom || ev.nodeId != kRatingCardNodeId) continue;
      if (ev.name == 'onRate' && ev.data != null) {
        state.applyRateEvent(decodeRatingCardRateEvent(ev.data!));
        changed = true;
      } else if (ev.name == 'onReset') {
        state.applyResetEvent();
        changed = true;
      }
    }
    if (changed) {
      _publish(propsDirty: true);
      _onStateChanged?.call();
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
    if (!_disposed && size.width > 0 && size.height > 0 && size != _layout.viewport) {
      _layout = ShowcaseSceneLayout.forViewport(size);
      _rebuildScene(propsDirty: false);
    }
  }

  @override
  void setGestureSettings({required double touchSlop}) {}

  @override
  void setReducedMotion(bool reduced) {}

  @override
  int? pressHit(Offset point) {
    if (_layout.ratingCardRect.contains(point)) return kRatingCardNodeId;
    if (_layout.secondaryRect.contains(point)) return kSecondaryNodeId;
    return kRootNodeId;
  }

  @override
  void focusOnPress(int hit) {}

  @override
  int? scrollableAt(Offset point) => null;

  @override
  bool isBlockedByModalBackdrop(Offset point) => false;

  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) =>
      false;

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
  }) =>
      false;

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
