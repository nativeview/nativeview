/// Pure-Dart [NvCanvasController] and flat `nv.text_input` [SceneReader] builder driving
/// [NvCanvasView] + [NvTextInputFlutterOverlay] + [NvTextInputTablePainter] without loading a
/// native dynamic library.
library;

import 'dart:math' as math;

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

const _textInputShape =
    TableShape(TextInputTable.key, TextInputTable.words, !TextInputTable.dense, TextInputTable.defaults);

/// Stores the `nv.res.text_input_spans` payload of [state] in [resources] and returns its resource
/// id (`0` when the field carries no spans).
int publishShowcaseSpans(TextInputShowcaseState state, InMemorySceneResources resources) {
  final spans = state.enableSpans ? buildShowcaseSpans(state.value) : null;
  if (spans == null || spans.isEmpty) {
    resources.map.remove(kShowcaseSpansResId);
    return 0;
  }
  resources.setPayload(kShowcaseSpansResId, TextInputTable.spansResourceKind, encodeTextInputSpans(spans));
  return kShowcaseSpansResId;
}

/// Builds a [SceneReader] carrying `nv.visual`, `nv.text_style`, and `nv.text_input` for [state].
SceneReader buildTextInputScene(
  TextInputShowcaseState state,
  Size viewportSize, {
  required int frameId,
  required bool spansDirty,
  required int spansResourceId,
}) {
  final width = math.max(
    120.0,
    (viewportSize.width.isFinite && viewportSize.width > 0) ? viewportSize.width : 480.0,
  );
  final fieldHeight = state.effectiveMultiline ? 116.0 : 44.0;
  final height = math.max(
    fieldHeight,
    (viewportSize.height.isFinite && viewportSize.height > 0) ? viewportSize.height : fieldHeight,
  );

  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width, height));
  final field = b.node(Rect.fromLTWH(0, 0, width, fieldHeight), parent: root);
  // Light card background with a rounded border so dark / styled ink is high-contrast.
  for (final (node, background) in <(int, int)>[(root, _rgba(248, 250, 252)), (field, _rgba(255, 255, 255))]) {
    b
      ..bits(visualShape, node, VisualTable.background, background)
      ..f32(typographyShape, node, TypographyTable.fontSize, 15.0)
      ..bits(typographyShape, node, TypographyTable.color, _rgba(15, 23, 42))
      ..explicit(typographyShape, node, <FieldSpec>[TypographyTable.fontSize, TypographyTable.color]);
  }
  b
    ..f32(visualShape, field, VisualTable.borderRadius, 8.0)
    ..f32(visualShape, field, VisualTable.borderWidth, 1.0)
    ..bits(visualShape, field, VisualTable.borderColor, _rgba(148, 163, 184))
    ..primary(_textInputShape, field)
    ..events(_textInputShape, field, TextInputTable.eventsWord,
        TextInputTable.listenerChange | TextInputTable.listenerSubmit)
    ..str(_textInputShape, field, TextInputTable.value, state.value)
    ..str(_textInputShape, field, TextInputTable.placeholder, state.placeholder)
    ..bits(_textInputShape, field, TextInputTable.multiline, state.multiline ? 1 : 0)
    ..bits(_textInputShape, field, TextInputTable.secure, state.secure ? 1 : 0)
    ..bits(_textInputShape, field, TextInputTable.readOnly, state.readOnly ? 1 : 0)
    ..bits(_textInputShape, field, TextInputTable.inputKind, state.inputKind)
    ..bits(_textInputShape, field, TextInputTable.inputMode, state.inputMode)
    ..optBits(_textInputShape, field, TextInputTable.autofill, state.autofill)
    ..bits(_textInputShape, field, TextInputTable.valueGen, state.valueGen)
    ..bits(_textInputShape, field, TextInputTable.spans, spansResourceId);
  return b.build(
    frameId: Key64(frameId, 0),
    sceneEpoch: 1,
    dirtyResources: spansDirty ? const <int>[kShowcaseSpansResId] : const <int>[],
  );
}

/// Interactive pure-Dart [NvCanvasController] backing [NvCanvasView] + [NvTextInputFlutterOverlay].
final class ShowcaseCanvasController extends NvSceneCanvasController {
  ShowcaseCanvasController(this.state, {VoidCallback? onTelemetryChanged})
      : _onTelemetryChanged = onTelemetryChanged,
        super(resources: InMemorySceneResources()) {
    _rebuildScene(spansDirty: true);
  }

  final TextInputShowcaseState state;
  final VoidCallback? _onTelemetryChanged;

  Size _viewport = const Size(520.0, 132.0);

  void syncFromState() => _rebuildScene(spansDirty: true);

  void _rebuildScene({required bool spansDirty, bool notify = true}) {
    final spansResId = publishShowcaseSpans(state, resources as InMemorySceneResources);
    publish(
      buildTextInputScene(
        state,
        _viewport,
        frameId: frameCount + 1,
        spansDirty: spansDirty,
        spansResourceId: spansResId,
      ),
      notify: notify,
    );
  }

  @override
  void handleEvents(List<RuntimeEvent> events) {
    var changed = false;
    for (final ev in events) {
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
      _rebuildScene(spansDirty: true);
      _onTelemetryChanged?.call();
    }
  }

  @override
  void setViewport(Size size, double devicePixelRatio) {
    if (!isDisposed && size.width > 0 && size.height > 0 && size != _viewport) {
      _viewport = size;
      _rebuildScene(spansDirty: false, notify: false);
    }
  }

  @override
  int? pressHit(Offset point) => kShowcaseInputNodeId;

  @override
  bool traverseFocus({
    required bool reverse,
    int flags = nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView,
  }) {
    if (isDisposed) return false;
    if (focusedNodeId == 0) {
      moveFocus(kShowcaseInputNodeId);
      return true;
    }
    if ((flags & nvFocusTraverseNoWrap) != 0) {
      moveFocus(0);
      return false;
    }
    moveFocus(kShowcaseInputNodeId);
    return true;
  }
}

int _rgba(int r, int g, int b, [int a = 255]) =>
    ((r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24)) & 0xFFFFFFFF;
