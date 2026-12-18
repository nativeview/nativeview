/// Pure-Dart [NvCanvasController] and flat `nv.native_component` [SceneReader] builder driving
/// [NvCanvasView] + [NvNativeComponentFlutterOverlay] without loading a native dynamic library.
library;

import 'dart:math' as math;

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

const _nativeComponentShape = TableShape(
    NativeComponentTable.key, NativeComponentTable.words, !NativeComponentTable.dense, NativeComponentTable.defaults);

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
  final b = SceneBuilder();
  final root = b.node(Offset.zero & layout.viewport);
  b
    ..bits(visualShape, root, VisualTable.background, _rgba(15, 23, 42))
    ..f32(visualShape, root, VisualTable.borderRadius, 12.0)
    ..f32(visualShape, root, VisualTable.borderWidth, 1.0)
    ..bits(visualShape, root, VisualTable.borderColor, _rgba(51, 65, 85));
  void typography(int node) => b
    ..f32(typographyShape, node, TypographyTable.fontSize, 14.0)
    ..bits(typographyShape, node, TypographyTable.color, _rgba(241, 245, 249))
    ..explicit(typographyShape, node, <FieldSpec>[TypographyTable.fontSize, TypographyTable.color]);
  void componentSlot(Rect rect, String component, int propsResId) {
    final node = b.node(rect, parent: root);
    typography(node);
    b
      ..f32(visualShape, node, VisualTable.borderRadius, 10.0)
      ..primary(_nativeComponentShape, node)
      ..str(_nativeComponentShape, node, NativeComponentTable.component, component)
      ..bits(_nativeComponentShape, node, NativeComponentTable.props, propsResId);
  }

  typography(root);
  componentSlot(layout.ratingCardRect, kRatingCardComponent, ratingPropsResId); // kRatingCardNodeId
  componentSlot(layout.secondaryRect, state.secondaryComponentName, secondaryPropsResId); // kSecondaryNodeId
  return b.build(
    frameId: Key64(frameId, 0),
    sceneEpoch: 1,
    dirtyResources: propsDirty ? <int>[ratingPropsResId, secondaryPropsResId] : const <int>[],
  );
}

/// Interactive pure-Dart [NvCanvasController] backing [NvCanvasView] +
/// [NvNativeComponentFlutterOverlay].
final class ShowcaseCanvasController extends NvSceneCanvasController {
  ShowcaseCanvasController(this.state, {VoidCallback? onStateChanged})
      : _onStateChanged = onStateChanged,
        super(resources: InMemorySceneResources()) {
    _rebuildScene(propsDirty: true);
  }

  final ShowcaseState state;
  final VoidCallback? _onStateChanged;

  /// Every [RuntimeEvent] received via [dispatch] (useful for host verification and tests).
  final List<RuntimeEvent> dispatchedEvents = <RuntimeEvent>[];

  ShowcaseSceneLayout _layout = ShowcaseSceneLayout.forViewport(
    const Size(640.0, kShowcaseStageHeight),
  );

  /// Exposes [ChangeNotifier.hasListeners] for lifecycle teardown verification.
  bool get hasActiveListeners => hasListeners;

  void syncFromState() {
    if (isDisposed) return;
    _rebuildScene(propsDirty: true);
  }

  void _rebuildScene({required bool propsDirty, bool notify = true}) {
    (resources as InMemorySceneResources)
      ..setPayload(
        kRatingCardPropsResId,
        NativeComponentTable.propsResourceKind,
        encodeRatingCardPropsWords(state.toRatingCardProps()),
      )
      ..setPayload(
        kSecondaryPropsResId,
        NativeComponentTable.propsResourceKind,
        encodeBannerPropsWords(
          reason: state.secondaryComponentName == kStatusBannerComponent
              ? 'registered-swap'
              : 'fallback-demo',
          label: 'Secondary component slot (${state.secondaryComponentName})',
        ),
      );
    publish(
      buildShowcaseScene(
        state,
        _layout,
        frameId: frameCount + 1,
        ratingPropsResId: kRatingCardPropsResId,
        secondaryPropsResId: kSecondaryPropsResId,
        propsDirty: propsDirty,
      ),
      notify: notify,
    );
  }

  @override
  void handleEvents(List<RuntimeEvent> events) {
    dispatchedEvents.addAll(events);
    var changed = false;
    for (final ev in events) {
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
      _rebuildScene(propsDirty: true);
      _onStateChanged?.call();
    }
  }

  @override
  void setViewport(Size size, double devicePixelRatio) {
    if (!isDisposed && size.width > 0 && size.height > 0 && size != _layout.viewport) {
      _layout = ShowcaseSceneLayout.forViewport(size);
      _rebuildScene(propsDirty: false, notify: false);
    }
  }
}

int _rgba(int r, int g, int b, [int a = 255]) =>
    ((r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24)) & 0xFFFFFFFF;
