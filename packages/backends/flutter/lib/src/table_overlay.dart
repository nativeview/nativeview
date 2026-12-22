/// Generic pluggable interactive widget overlay extension point for [NvCanvasView] (zero
/// capability-specific knowledge): captures frame-independent node snapshots in paint order
/// (honoring top-layer modals, scroll shifts, visibility, and overflow clipping) and mounts
/// Flutter overlay widgets aligned to each matching node's live visual rect.
library;

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform, kIsWeb, listEquals;
import 'package:flutter/services.dart' show StandardMessageCodec;
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';

export '../platform_errors.dart';

import 'canvas_controller.dart';
import 'scene_effects.dart';
import 'scene_style.dart';
import 'scene_tree.dart';
import 'table_dispatch.dart' show NvTableLeaf;

/// Immutable per-node snapshot captured from one published scene frame for an [NvTableOverlay].
abstract class NvOverlayNodeSnapshot {
  const NvOverlayNodeSnapshot({
    required this.nodeId,
    required this.rect,
    required this.textStyle,
    required this.visible,
    required this.disabled,
    required this.zOrder,
    this.clipRect,
    this.transform,
  });

  /// Stable raw `NodeId` of this node (used to key overlay widget state across frames).
  final int nodeId;

  /// On-screen logical-point rect of this node (scroll shifts and top-layer hoist applied).
  final Rect rect;

  /// Inherited `Typography` style resolved for this node.
  final NvTextStyle textStyle;

  /// `false` when hidden by `visibility: hidden` (on this node or an ancestor).
  final bool visible;

  /// `true` when `Interaction.disabled` is set.
  final bool disabled;

  /// Monotonic paint-order index within the captured frame.
  final int zOrder;

  /// Optional ancestor clip rect in surface coordinates (from scroll/overflow clipping).
  final Rect? clipRect;

  /// Optional non-translation 2D affine surface transform accumulated from this node & ancestors.
  final NvAffine2D? transform;
}

/// Pluggable interactive Flutter widget overlay for nodes carrying a module table [tableKey].
abstract class NvTableOverlay<S extends NvOverlayNodeSnapshot> implements NvTableLeaf {
  const NvTableOverlay();

  /// When `true` (default), [NvScenePainter] and [NvCanvasSemanticsAssembler] skip painting and
  /// synthesizing duplicate semantics for nodes actively mounted by this overlay.
  bool get suppressesTablePainter => true;

  /// When `true`, [NvScenePainter] also skips painting the node's `nv.visual` background and
  /// border underneath the overlay (e.g. a native button that renders its own rounded chrome).
  bool get ownsBoxChrome => false;

  /// When `true`, [NvCanvasController] registers [measureLeaf] with the runtime via
  /// `set_leaf_measurer` (`ABI v19`) for nodes carrying [tableKey].
  bool get hasLeafMeasurer => false;

  /// Measures intrinsic content-box dimensions for a standalone leaf node during runtime layout;
  /// return `null` to defer (always return `null` when `input.hasVisualChildren` is `true`).
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) => null;

  /// When `true` for [snapshot], [NvCanvasView] suppresses fallback raw `POINTER_DOWN` onto this
  /// node so native pointer controls (`ColorPicker`, `SegmentedControl`, `Slider`) never race
  /// Skia fallback handlers, while preserving top-layer modal barriers and light-dismiss.
  bool ownsNativePointer(S snapshot) => false;

  /// Type-erased helper invoked by [captureTableOverlays] to query [ownsNativePointer].
  bool ownsNativePointerErased(NvOverlayNodeSnapshot snapshot) => ownsNativePointer(snapshot as S);

  /// When `true`, this overlay manages a Flutter [FocusNode] synchronized with
  /// [NvCanvasController.focusedNode] (for example `NvTextInputFlutterOverlay`'s `EditableText`),
  /// so [NvCanvasView] lets it keep primary focus while its node is focused instead of reclaiming
  /// primary focus onto the canvas [FocusNode].
  bool get ownsKeyboardFocus => false;

  /// Captures a frame-independent snapshot for node [index] while [tree] is borrowed.
  /// [resources] exposes published resource payloads (valid only during this call: copy what the
  /// snapshot keeps). Return `null` to omit an overlay widget for this node on this frame.
  S? capture(
    NvSceneTree tree,
    TableReader table,
    int row,
    int index,
    Rect visualRect,
    NvTextStyle textStyle, {
    required bool visible,
    required bool disabled,
    required int zOrder,
    Rect? clipRect,
    NvAffine2D? transform,
    NvSceneResources? resources,
  });

  /// Builds the positioned interactive widget for [snapshot].
  Widget buildOverlay(BuildContext context, NvCanvasController controller, S snapshot);

  /// Type-erased helper invoked by [NvCanvasView] to build an overlay widget from [snapshot].
  Widget buildErased(BuildContext context, NvCanvasController controller, NvOverlayNodeSnapshot snapshot) =>
      buildOverlay(context, controller, snapshot as S);
}

/// One captured overlay entry ready for mounting inside [NvCanvasView]'s overlay stack.
final class NvCapturedOverlay {
  const NvCapturedOverlay(this.overlay, this.snapshot, [this.occluders = const <Rect>[]]);

  final NvTableOverlay<NvOverlayNodeSnapshot> overlay;
  final NvOverlayNodeSnapshot snapshot;

  /// Surface rects of top-layer content (popovers, menus, dialogs) the canvas paints above this
  /// node: the mounted widget is clipped out of them so drawn top layers stay on top of it.
  final List<Rect> occluders;
}

/// Frame snapshot of all active [NvTableOverlay] instances for one [NvCanvasView].
final class NvOverlayCapture {
  const NvOverlayCapture(
    this.sceneEpoch,
    this.entries,
    this.suppressedNodeIds, [
    this.chromeOwnedNodeIds = const <int>{},
    this.nativePointerNodeIds = const <int>{},
  ]);

  static const NvOverlayCapture empty = NvOverlayCapture(0, <NvCapturedOverlay>[], <int>{}, <int>{}, <int>{});

  final int sceneEpoch;
  final List<NvCapturedOverlay> entries;
  final Set<int> suppressedNodeIds;
  final Set<int> chromeOwnedNodeIds;
  final Set<int> nativePointerNodeIds;

  /// `true` when [other] mounts identical overlays with equal snapshots and suppression sets.
  bool sameAs(NvOverlayCapture other) {
    if (identical(this, other)) return true;
    if (entries.isEmpty &&
        other.entries.isEmpty &&
        suppressedNodeIds.isEmpty &&
        other.suppressedNodeIds.isEmpty &&
        chromeOwnedNodeIds.isEmpty &&
        other.chromeOwnedNodeIds.isEmpty &&
        nativePointerNodeIds.isEmpty &&
        other.nativePointerNodeIds.isEmpty) {
      return true;
    }
    if (sceneEpoch != other.sceneEpoch ||
        entries.length != other.entries.length ||
        !sameIntSet(suppressedNodeIds, other.suppressedNodeIds) ||
        !sameIntSet(chromeOwnedNodeIds, other.chromeOwnedNodeIds) ||
        !sameIntSet(nativePointerNodeIds, other.nativePointerNodeIds)) {
      return false;
    }
    for (var i = 0; i < entries.length; i++) {
      final a = entries[i], b = other.entries[i];
      if (!identical(a.overlay, b.overlay) || a.snapshot != b.snapshot || !listEquals(a.occluders, b.occluders)) return false;
    }
    return true;
  }
}

/// Package-internal zero-alloc set equality for `Set<int>?`.
bool sameIntSet(Set<int>? a, Set<int>? b) {
  if (identical(a, b)) return true;
  final lenA = a?.length ?? 0, lenB = b?.length ?? 0;
  if (lenA != lenB) return false;
  if (lenA == 0) return true;
  for (final v in a!) {
    if (!b!.contains(v)) return false;
  }
  return true;
}

/// Captures active [overlays] from [tree] in exact paint order. Returns [NvOverlayCapture.empty]
/// in O(overlays) with zero allocations when no registered overlay table has live rows.
NvOverlayCapture captureTableOverlays(
  NvSceneTree tree,
  List<NvTableOverlay<NvOverlayNodeSnapshot>> overlays, {
  String? defaultFontFamily,
  NvTreeWalk? walk,
  NvSceneResources? resources,
}) {
  if (overlays.isEmpty) return NvOverlayCapture.empty;
  final s = tree.s;
  final root = tree.root;
  if (root < 0) return NvOverlayCapture.empty;
  List<(NvTableOverlay<NvOverlayNodeSnapshot>, TableReader)>? bound;
  for (final overlay in overlays) {
    final table = s.findTable(overlay.tableKey);
    if (table != null && table.rowCount > 0) {
      (bound ??= <(NvTableOverlay<NvOverlayNodeSnapshot>, TableReader)>[]).add((overlay, table));
    }
  }
  if (bound == null) return NvOverlayCapture.empty;

  final typo = s.findTable(TypographyTable.key);
  final w = tree.walk(walk);
  final entries = <NvCapturedOverlay>[];
  final suppressed = <int>{};
  final chromeOwned = <int>{};
  final nativePointer = <int>{};
  var zOrder = 0;
  final layerRects = <Rect>[];
  var layer = -1;

  void visit(int index, Offset shift, bool parentHidden, bool parentDisabled, NvTextStyle inherited, Rect? clip, NvAffine2D? parentTf) {
    if (!w.enter(index) || tree.isDisplayNone(index)) return;
    final v = tree.visual;
    final vr = s.rowOf(v, index);
    final hidden = vr < 0
        ? parentHidden
        : switch (v!.enumValue(vr, VisualTable.visibility)) {
            NvVisibility.visible => false,
            NvVisibility.hidden => true,
            _ => parentHidden,
          };
    if (vr >= 0 && v!.f32(vr, VisualTable.opacity).clamp(0.0, 1.0) <= 0.001) return;

    final ir = s.rowOf(tree.interaction, index);
    final disabled = parentDisabled || (ir >= 0 && tree.interaction!.boolean(ir, InteractionTable.disabled));
    final localRect = tree.rectOf(index).shift(-shift);
    final tr = s.rowOf(tree.transform, index);
    final effTf = tr >= 0
        ? (parentTf == null
            ? nvSurfaceTransformMatrix(tree.transform!, tr, localRect)
            : nvComposeAffine(parentTf, nvSurfaceTransformMatrix(tree.transform!, tr, localRect)))
        : parentTf;
    final pureTranslate = effTf != null &&
        (effTf.a - 1.0).abs() <= 1e-6 &&
        effTf.b.abs() <= 1e-6 &&
        effTf.c.abs() <= 1e-6 &&
        (effTf.d - 1.0).abs() <= 1e-6;
    final rect = pureTranslate ? localRect.shift(Offset(effTf.tx, effTf.ty)) : localRect;
    final bounds = effTf == null ? rect : (pureTranslate ? rect : nvTransformRectBounds(effTf, localRect));
    final overlayTf = (effTf == null || pureTranslate) ? null : effTf;
    final style = inherited.resolve(s, typo, index, resources: resources);
    if (!hidden && bounds.width > 0 && bounds.height > 0 && (clip == null || !bounds.intersect(clip).isEmpty)) {
      for (final (overlay, table) in bound!) {
        final row = s.rowOf(table, index);
        if (row < 0) continue;
        final snap = overlay.capture(tree, table, row, index, rect, style,
            visible: !hidden, disabled: disabled, zOrder: zOrder++, clipRect: clip, transform: overlayTf, resources: resources);
        if (snap != null) {
          entries.add(NvCapturedOverlay(overlay, snap, [
            for (var j = layer + 1; j < layerRects.length; j++)
              if (layerRects[j].overlaps(bounds)) layerRects[j],
          ]));
          if (overlay.suppressesTablePainter) suppressed.add(snap.nodeId);
          if (overlay.ownsBoxChrome) chromeOwned.add(snap.nodeId);
          if (overlay.ownsNativePointerErased(snap)) nativePointer.add(snap.nodeId);
        }
      }
    }

    final childClip = tree.clipsChildren(index) ? (clip == null ? bounds : clip.intersect(bounds)) : clip;
    final childShift = shift + tree.scrollShift(index);
    for (final kid in tree.paintOrder(index)) {
      visit(kid, childShift, hidden, disabled, style, childClip, effTf);
    }
  }

  final baseStyle = NvTextStyle(fontFamily: defaultFontFamily);
  final ov = s.overlays;
  final modal = ov.find(s.facts.topmostModal);
  final first = modal < 0 ? 0 : modal;
  // Top layers paint in order above the root and above each other.
  for (var k = first; k < ov.count; k++) {
    final ovIdx = s.indexOf(ov.nodeId(k));
    layerRects.add(ovIdx < 0 ? Rect.zero : Offset(ov.x(k), ov.y(k)) & tree.rectOf(ovIdx).size);
  }
  layer = -1;
  if (modal < 0) visit(root, Offset.zero, false, false, baseStyle, null, null);
  for (var k = first; k < ov.count; k++) {
    layer = k - first;
    final ovIdx = s.indexOf(ov.nodeId(k));
    if (ovIdx < 0) continue;
    visit(ovIdx, Offset(s.x(ovIdx) - ov.x(k), s.y(ovIdx) - ov.y(k)), false, false, baseStyle, null, null);
  }
  return entries.isEmpty && suppressed.isEmpty && chromeOwned.isEmpty && nativePointer.isEmpty
      ? NvOverlayCapture.empty
      : NvOverlayCapture(s.sceneEpoch, entries, suppressed, chromeOwned, nativePointer);
}

/// Shared lifecycle base for host-bound [NvTableOverlay] mount widgets (`initState`, host-swap
/// release on `didUpdateWidget`, and teardown on `dispose`).
abstract class NvHostOverlayState<W extends StatefulWidget, H extends Object, S> extends State<W> {
  final Object viewToken = Object();

  H hostOf(W widget);
  S snapshotOf(W widget);
  void syncBinding(H host, S snapshot);
  void releaseBinding(H host);

  @override
  void initState() {
    super.initState();
    syncBinding(hostOf(widget), snapshotOf(widget));
  }

  @override
  void didUpdateWidget(covariant W oldWidget) {
    super.didUpdateWidget(oldWidget);
    final prevHost = hostOf(oldWidget);
    if (!identical(prevHost, hostOf(widget))) releaseBinding(prevHost);
    syncBinding(hostOf(widget), snapshotOf(widget));
  }

  @override
  void dispose() {
    releaseBinding(hostOf(widget));
    super.dispose();
  }
}

/// Mounts the platform-native Flutter PlatformView (`HtmlElementView` / `UiKitView` / `AppKitView`
/// / `AndroidView`) for [sessionId], or `SizedBox.shrink()` when unbound (`sessionId <= 0`).
Widget nvBuildOverlayPlatformView({
  required int sessionId,
  required String viewType,
  required Map<String, Object?> creationParams,
  TargetPlatform? platformOverride,
}) {
  if (sessionId <= 0) return const SizedBox.shrink();
  final key = ValueKey<int>(sessionId);
  if (kIsWeb) return HtmlElementView(key: key, viewType: viewType, creationParams: creationParams);
  return switch (platformOverride ?? defaultTargetPlatform) {
    TargetPlatform.iOS => UiKitView(key: key, viewType: viewType, creationParams: creationParams, creationParamsCodec: const StandardMessageCodec()),
    TargetPlatform.macOS => AppKitView(key: key, viewType: viewType, creationParams: creationParams, creationParamsCodec: const StandardMessageCodec()),
    TargetPlatform.android => AndroidView(key: key, viewType: viewType, creationParams: creationParams, creationParamsCodec: const StandardMessageCodec()),
    _ => SizedBox.expand(key: key),
  };
}

/// Activation helpers over [NvCanvasController.dispatch], shared by every overlay (and by test
/// fakes implementing the controller).
extension NvCanvasPress on NvCanvasController {
  /// Dispatches a timestamped [RuntimeEvent.press] on [nodeId] at the center of its on-screen
  /// [rect]: the activation a native overlay control (button, checkbox, switch) reports.
  void dispatchPressAt(int nodeId, Rect rect) {
    final center = rect.center;
    dispatch(<RuntimeEvent>[
      RuntimeEvent.press(nodeId, center.dx, center.dy, timestampUs: DateTime.now().microsecondsSinceEpoch),
    ]);
  }
}
