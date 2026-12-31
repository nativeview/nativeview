/// Generic pluggable interactive widget overlay extension point for [NvCanvasView] (zero
/// capability-specific knowledge): captures frame-independent node snapshots in paint order
/// (honoring top-layer modals, scroll shifts, visibility, and overflow clipping) and mounts
/// Flutter overlay widgets aligned to each matching node's live visual rect.
library;

import 'dart:math' as math;
import 'dart:typed_data';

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

  /// A press ends the edit of a field, and the app may open another one in answer. Called before the focus moves, so that an
  /// overlay for text can keep the keyboard on the screen until then.
  void beforePressMovesFocus() {}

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

/// Surface-space geometry of one drawn top-layer occluder (possibly transformed by `nv.transform`).
final class NvOverlayOccluder {
  const NvOverlayOccluder({
    required this.rect,
    required this.bounds,
    this.transform,
    this.clippedPolygon,
    this.borderRadius = 0.0,
    this.continuous = false,
  });

  /// Untransformed surface rect of the top-layer root at its hoisted viewport origin.
  final Rect rect;

  /// Axis-aligned surface bounding box after applying [transform] (equals [rect] when untransformed).
  final Rect bounds;

  /// Optional column-major 4×4 surface transform matrix (2D affine or 3D projective), `null` when untransformed.
  final Float64List? transform;

  /// Near-plane (`w > eps`) Sutherland-Hodgman clipped surface polygon when a 3D top layer crosses `w <= 0`.
  final List<Offset>? clippedPolygon;

  /// Clamped corner radius of the top-layer box.
  final double borderRadius;
  final bool continuous;

  /// Exact surface-space clip path of this occluder.
  Path toSurfacePath() {
    if (clippedPolygon case final poly?) return Path()..addPolygon(poly, true);
    final p = nvBoxPath(rect, borderRadius, continuous);
    return transform == null ? p : p.transform(transform!);
  }

  @override
  bool operator ==(Object other) {
    if (identical(this, other)) return true;
    if (other is! NvOverlayOccluder ||
        rect != other.rect ||
        bounds != other.bounds ||
        borderRadius != other.borderRadius ||
        continuous != other.continuous ||
        !listEquals(clippedPolygon, other.clippedPolygon)) {
      return false;
    }
    final a = transform, b = other.transform;
    if (identical(a, b)) return true;
    if (a == null || b == null || a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }

  @override
  int get hashCode => Object.hash(
      rect, bounds, borderRadius, continuous,
      clippedPolygon == null ? null : Object.hashAll(clippedPolygon!),
      transform == null ? null : Object.hashAll(transform!));
}

/// One captured overlay entry ready for mounting inside [NvCanvasView]'s overlay stack.
final class NvCapturedOverlay {
  const NvCapturedOverlay(this.overlay, this.snapshot, [this.occluders = const <NvOverlayOccluder>[]]);

  final NvTableOverlay<NvOverlayNodeSnapshot> overlay;
  final NvOverlayNodeSnapshot snapshot;

  /// Surface geometry of top-layer content (popovers, menus, dialogs — including transformed ones)
  /// the canvas paints above this node: the mounted widget is clipped out of them so drawn top
  /// layers stay on top of it for both painting and hit-testing.
  final List<NvOverlayOccluder> occluders;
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
  final layerOccluders = <NvOverlayOccluder?>[];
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
    final nodeShift = shift - tree.stickyOffset(index);
    final localRect = tree.rectOf(index).shift(-nodeShift);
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
            for (var j = layer + 1; j < layerOccluders.length; j++)
              if (layerOccluders[j] case final occ? when occ.bounds.overlaps(bounds)) occ,
          ]));
          if (overlay.suppressesTablePainter) suppressed.add(snap.nodeId);
          if (overlay.ownsBoxChrome) chromeOwned.add(snap.nodeId);
          if (overlay.ownsNativePointerErased(snap)) nativePointer.add(snap.nodeId);
        }
      }
    }

    final childClip = tree.clipsChildren(index) ? (clip == null ? bounds : clip.intersect(bounds)) : clip;
    final childShift = nodeShift + tree.scrollShift(index);
    for (final kid in tree.paintOrder(index)) {
      visit(kid, childShift, hidden, disabled, style, childClip, effTf);
    }
  }

  final baseStyle = NvTextStyle(fontFamily: defaultFontFamily);
  final ov = s.overlays;
  final modal = ov.find(s.facts.topmostModal);
  final first = modal < 0 ? 0 : modal;
  // Top layers paint in order above the root and above each other. Capture each visible top
  // layer's exact transformed geometry (2D affine or 3D projective) so underlying overlay widgets
  // clip accurately against rotated, scaled, skewed, or tilted top layers.
  for (var k = first; k < ov.count; k++) {
    final ovIdx = s.indexOf(ov.nodeId(k));
    layerOccluders.add(_captureTopLayerOccluder(tree, ovIdx, Offset(ov.x(k), ov.y(k))));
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

NvOverlayOccluder? _captureTopLayerOccluder(NvSceneTree tree, int ovIdx, Offset origin) {
  if (ovIdx < 0 || tree.isDisplayNone(ovIdx)) return null;
  final s = tree.s;
  final vis = tree.visual;
  final vr = s.rowOf(vis, ovIdx);
  var radius = 0.0;
  var continuous = false;
  if (vr >= 0) {
    if (vis!.enumValue(vr, VisualTable.visibility) == NvVisibility.hidden) return null;
    if (vis.f32(vr, VisualTable.opacity).clamp(0.0, 1.0) <= 0.001) return null;
    final rawR = vis.f32(vr, VisualTable.borderRadius);
    if (rawR.isFinite && rawR > 0.0) radius = rawR;
    continuous = vis.enumValue(vr, VisualTable.cornerCurve) == NvCornerCurve.continuous;
  }
  final size = tree.rectOf(ovIdx).size;
  if (!(size.width > 0.0) || !(size.height > 0.0)) return null;
  final baseRect = origin & size;
  final clampedRadius = radius > 0.0 ? math.min(radius, math.min(size.width, size.height) * 0.5) : 0.0;
  final tr = s.rowOf(tree.transform, ovIdx);
  if (tr < 0 || !nvTransformHasOps(tree.transform!, tr)) {
    return NvOverlayOccluder(rect: baseRect, bounds: baseRect, borderRadius: clampedRadius, continuous: continuous);
  }
  final tf = tree.transform!;
  if (nvTransformHas3D(tf, tr)) {
    final m4 = nvSurfaceTransformMatrix3D(tf, tr, baseRect);
    if (nvTransformBackfaceHidden(tf, tr) && nvMat4IsBackface(m4, baseRect.center.dx, baseRect.center.dy)) {
      return null;
    }
    final projected = _project3DOccluder(m4, baseRect);
    if (projected == null || projected.bounds.isEmpty) return null;
    return NvOverlayOccluder(
      rect: baseRect,
      bounds: projected.bounds,
      transform: m4,
      clippedPolygon: projected.clippedPolygon,
      borderRadius: clampedRadius,
      continuous: continuous,
    );
  }
  final aff = nvSurfaceTransformMatrix(tf, tr, baseRect);
  final det = aff.a * aff.d - aff.b * aff.c;
  if (!det.isFinite || det.abs() < 1e-8) return null;
  final bounds = nvTransformRectBounds(aff, baseRect);
  if (bounds.isEmpty) return null;
  return NvOverlayOccluder(
    rect: baseRect,
    bounds: bounds,
    transform: nvMatrix4FromAffine(aff),
    borderRadius: clampedRadius,
    continuous: continuous,
  );
}

({Rect bounds, List<Offset>? clippedPolygon})? _project3DOccluder(Float64List m, Rect r) {
  const double wEps = 1e-4;
  final corners = <(double, double, double)>[
    for (final (px, py) in <(double, double)>[
      (r.left, r.top), (r.right, r.top), (r.right, r.bottom), (r.left, r.bottom),
    ])
      (
        m[0] * px + m[4] * py + m[12],
        m[1] * px + m[5] * py + m[13],
        m[3] * px + m[7] * py + m[15],
      ),
  ];
  var anyBehind = false;
  for (final (x, y, w) in corners) {
    if (!x.isFinite || !y.isFinite || !w.isFinite) return null;
    if (w <= wEps) anyBehind = true;
  }
  List<(double, double, double)> poly = corners;
  if (anyBehind) {
    final clipped = <(double, double, double)>[];
    for (var i = 0; i < corners.length; i++) {
      final a = corners[i];
      final b = corners[(i + 1) % corners.length];
      final aIn = a.$3 > wEps, bIn = b.$3 > wEps;
      if (aIn) clipped.add(a);
      if (aIn != bIn) {
        final t = (wEps - a.$3) / (b.$3 - a.$3);
        clipped.add((a.$1 + (b.$1 - a.$1) * t, a.$2 + (b.$2 - a.$2) * t, wEps));
      }
    }
    if (clipped.length < 3) return null;
    poly = clipped;
  }
  var minX = double.infinity, minY = double.infinity;
  var maxX = double.negativeInfinity, maxY = double.negativeInfinity;
  final projected = anyBehind ? <Offset>[] : null;
  for (final (hx, hy, hw) in poly) {
    final sx = hx / hw, sy = hy / hw;
    if (!sx.isFinite || !sy.isFinite) return null;
    if (sx < minX) minX = sx;
    if (sy < minY) minY = sy;
    if (sx > maxX) maxX = sx;
    if (sy > maxY) maxY = sy;
    projected?.add(Offset(sx, sy));
  }
  return (bounds: Rect.fromLTRB(minX, minY, maxX, maxY), clippedPolygon: projected);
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
