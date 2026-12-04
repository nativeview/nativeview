/// Generic pluggable interactive widget overlay extension point for [NveCanvasView] (zero
/// capability-specific knowledge): captures frame-independent node snapshots in paint order
/// (honoring top-layer modals, scroll shifts, visibility, and overflow clipping) and mounts
/// Flutter overlay widgets aligned to each matching node's live visual rect.
library;

import 'package:flutter/widgets.dart';
import 'package:nve_host/nve_host.dart';

import 'nve_canvas_controller.dart';
import 'scene_style.dart';
import 'scene_tree.dart';

/// Immutable per-node snapshot captured from one published scene frame for an [NveTableOverlay].
abstract class NveOverlayNodeSnapshot {
  const NveOverlayNodeSnapshot({
    required this.nodeId,
    required this.rect,
    required this.textStyle,
    required this.visible,
    required this.disabled,
    required this.zOrder,
    this.clipRect,
  });

  /// Stable raw `NodeId` of this node (used to key overlay widget state across frames).
  final int nodeId;

  /// On-screen logical-point rect of this node (scroll shifts and top-layer hoist applied).
  final Rect rect;

  /// Inherited `Typography` style resolved for this node.
  final NveTextStyle textStyle;

  /// `false` when hidden by `visibility: hidden` (on this node or an ancestor).
  final bool visible;

  /// `true` when `Interaction.disabled` is set.
  final bool disabled;

  /// Monotonic paint-order index within the captured frame.
  final int zOrder;

  /// Optional ancestor clip rect in surface coordinates (from scroll/overflow clipping).
  final Rect? clipRect;
}

/// Pluggable interactive Flutter widget overlay for nodes carrying a module table [tableKey].
abstract class NveTableOverlay<S extends NveOverlayNodeSnapshot> {
  const NveTableOverlay();

  /// Published word-table key this overlay owns.
  Key64 get tableKey;

  /// When `true` (default), [NveScenePainter] and [NveCanvasSemanticsAssembler] skip painting and
  /// synthesizing duplicate semantics for nodes actively mounted by this overlay.
  bool get suppressesTablePainter => true;

  /// Captures a frame-independent snapshot for node [index] while [tree] is borrowed.
  /// Return `null` to omit an overlay widget for this node on this frame.
  S? capture(
    NveSceneTree tree,
    TableReader table,
    int row,
    int index,
    Rect visualRect,
    NveTextStyle textStyle, {
    required bool visible,
    required bool disabled,
    required int zOrder,
    Rect? clipRect,
  });

  /// Builds the positioned interactive widget for [snapshot].
  Widget buildOverlay(BuildContext context, NveCanvasController controller, S snapshot);

  /// Type-erased helper invoked by [NveCanvasView] to build an overlay widget from [snapshot].
  Widget buildErased(BuildContext context, NveCanvasController controller, NveOverlayNodeSnapshot snapshot) =>
      buildOverlay(context, controller, snapshot as S);
}

/// One captured overlay entry ready for mounting inside [NveCanvasView]'s overlay stack.
final class NveCapturedOverlay {
  const NveCapturedOverlay(this.overlay, this.snapshot);

  final NveTableOverlay<NveOverlayNodeSnapshot> overlay;
  final NveOverlayNodeSnapshot snapshot;
}

/// Frame snapshot of all active [NveTableOverlay] instances for one [NveCanvasView].
final class NveOverlayCapture {
  const NveOverlayCapture(this.sceneEpoch, this.entries, this.suppressedNodeIds);

  static const NveOverlayCapture empty = NveOverlayCapture(0, <NveCapturedOverlay>[], <int>{});

  final int sceneEpoch;
  final List<NveCapturedOverlay> entries;
  final Set<int> suppressedNodeIds;

  /// `true` when [other] mounts identical overlays with equal snapshots and suppression sets.
  bool sameAs(NveOverlayCapture other) {
    if (identical(this, other)) return true;
    if (entries.isEmpty && other.entries.isEmpty && suppressedNodeIds.isEmpty && other.suppressedNodeIds.isEmpty) return true;
    if (sceneEpoch != other.sceneEpoch || entries.length != other.entries.length || !sameIntSet(suppressedNodeIds, other.suppressedNodeIds)) return false;
    for (var i = 0; i < entries.length; i++) {
      if (!identical(entries[i].overlay, other.entries[i].overlay) || entries[i].snapshot != other.entries[i].snapshot) return false;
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

/// Captures active [overlays] from [tree] in exact paint order. Returns [NveOverlayCapture.empty]
/// in O(overlays) with zero allocations when no registered overlay table has live rows.
NveOverlayCapture captureTableOverlays(
  NveSceneTree tree,
  List<NveTableOverlay<NveOverlayNodeSnapshot>> overlays, {
  String? defaultFontFamily,
  NveTreeWalk? walk,
}) {
  if (overlays.isEmpty) return NveOverlayCapture.empty;
  final s = tree.s;
  final root = tree.root;
  if (root < 0) return NveOverlayCapture.empty;
  List<(NveTableOverlay<NveOverlayNodeSnapshot>, TableReader)>? bound;
  for (final overlay in overlays) {
    final table = s.findTable(overlay.tableKey);
    if (table != null && table.rowCount > 0) {
      (bound ??= <(NveTableOverlay<NveOverlayNodeSnapshot>, TableReader)>[]).add((overlay, table));
    }
  }
  if (bound == null) return NveOverlayCapture.empty;

  final typo = s.findTable(TypographyTable.key);
  final w = tree.walk(walk);
  final entries = <NveCapturedOverlay>[];
  final suppressed = <int>{};
  var zOrder = 0;

  void visit(int index, Offset shift, bool parentHidden, NveTextStyle inherited, Rect? clip) {
    if (!w.enter(index) || tree.isDisplayNone(index)) return;
    final v = tree.visual;
    final vr = s.rowOf(v, index);
    final hidden = vr < 0
        ? parentHidden
        : switch (v!.enumValue(vr, VisualTable.visibility)) {
            NveVisibility.visible => false,
            NveVisibility.hidden => true,
            _ => parentHidden,
          };
    if (vr >= 0 && v!.f32(vr, VisualTable.opacity).clamp(0.0, 1.0) <= 0.001) return;

    final rect = tree.rectOf(index).shift(-shift);
    final style = inherited.resolve(s, typo, index);
    if (!hidden && rect.width > 0 && rect.height > 0 && (clip == null || !rect.intersect(clip).isEmpty)) {
      final ir = s.rowOf(tree.interaction, index);
      final disabled = ir >= 0 && tree.interaction!.boolean(ir, InteractionTable.disabled);
      for (final (overlay, table) in bound!) {
        final row = s.rowOf(table, index);
        if (row < 0) continue;
        final snap = overlay.capture(tree, table, row, index, rect, style,
            visible: !hidden, disabled: disabled, zOrder: zOrder++, clipRect: clip);
        if (snap != null) {
          entries.add(NveCapturedOverlay(overlay, snap));
          if (overlay.suppressesTablePainter) suppressed.add(snap.nodeId);
        }
      }
    }

    final childClip = tree.clipsChildren(index) ? (clip == null ? rect : clip.intersect(rect)) : clip;
    final childShift = shift + tree.scrollShift(index);
    for (final kid in tree.paintOrder(index)) {
      visit(kid, childShift, hidden, style, childClip);
    }
  }

  final baseStyle = NveTextStyle(fontFamily: defaultFontFamily);
  final ov = s.overlays;
  final modal = ov.find(s.facts.topmostModal);
  if (modal < 0) visit(root, Offset.zero, false, baseStyle, null);
  for (var k = modal < 0 ? 0 : modal; k < ov.count; k++) {
    final ovIdx = s.indexOf(ov.nodeId(k));
    if (ovIdx < 0) continue;
    visit(ovIdx, Offset(s.x(ovIdx) - ov.x(k), s.y(ovIdx) - ov.y(k)), false, baseStyle, null);
  }
  return entries.isEmpty && suppressed.isEmpty ? NveOverlayCapture.empty : NveOverlayCapture(s.sceneEpoch, entries, suppressed);
}
