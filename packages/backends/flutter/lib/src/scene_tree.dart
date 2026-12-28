/// Tree queries shared by painting, hit-testing, scrolling, and semantics over one borrowed
/// [SceneReader] frame: paint order (`z_index`), clipping, `display: none`, visual rects
/// (published rects are pre-scroll; ancestors' scroll shifts are subtracted here), and point
/// queries. Valid only inside the `withScene` scope that produced the reader.
library;

import 'dart:typed_data' show Float64List, Uint32List, Uint8List;
import 'dart:ui' show Offset, Rect, Size;

import 'package:nativeview_host/nativeview_host.dart';

import 'scene_effects.dart';

/// Canonical payload bytes of published resources (`Resource::encode`), valid while the scene
/// that referenced them is held.
abstract interface class NvSceneResources {
  /// Payload of [resourceId] when its kind matches [expectedKind], or `null` when unknown,
  /// mismatched, or not exposed.
  Uint8List? payload(int resourceId, {required Key64 expectedKind});

  /// Content versions of this source's resources (owned by the source, one per runtime session).
  ResourceVersions get versions;
}

/// Visit marks of one recursive tree walk: [enter] admits each live slot once, so a corrupt frame
/// whose children slab forms a cycle (or lists one child twice) ends after at most
/// `nodeCapacity` visits instead of hanging the UI isolate.
final class NvTreeWalk {
  /// Reusable marks: keep one per walker (painter, semantics, hit testing) and pass it to
  /// [NvSceneTree.walk]; each walk bumps an epoch instead of allocating or clearing.
  NvTreeWalk();

  Uint32List _seen = Uint32List(0);
  int _capacity = 0;
  int _epoch = 0;

  void _begin(int capacity) {
    if (_seen.length < capacity) {
      _seen = Uint32List(capacity);
      _epoch = 0;
    }
    _capacity = capacity;
    if (++_epoch > 0xFFFFFFFF) {
      _seen.fillRange(0, _seen.length, 0);
      _epoch = 1;
    }
  }

  /// `true` the first time [index] (a valid slot) is entered in this walk.
  bool enter(int index) {
    if (index <= 0 || index >= _capacity || _seen[index] == _epoch) {
      return false;
    }
    _seen[index] = _epoch;
    return true;
  }
}

final class NvSceneTree {
  NvSceneTree(this.s, {this.resources, this.boxShapes})
      : visual = s.findTable(VisualTable.key),
        layout = s.findTable(LayoutTable.key),
        scroll = s.findTable(ScrollTable.key),
        interaction = s.findTable(InteractionTable.key),
        transform = s.findTable(TransformTable.key);

  final SceneReader s;
  final NvSceneResources? resources;
  final NvBoxShapeResolver? boxShapes;
  final TableReader? visual;
  final TableReader? layout;
  final TableReader? scroll;
  final TableReader? interaction;
  final TableReader? transform;

  /// Decoded `Visual::text_highlights` spans for node [index] (empty when absent).
  List<NvTextHighlightSpan> textHighlightsOf(int index) {
    final tbl = visual;
    final res = resources;
    if (tbl == null || res == null) return const <NvTextHighlightSpan>[];
    final row = s.rowOf(tbl, index);
    if (row < 0) return const <NvTextHighlightSpan>[];
    final id = tbl.resource(row, VisualTable.textHighlights);
    if (id == 0) return const <NvTextHighlightSpan>[];
    return nvDecodeTextHighlights(res.payload(id, expectedKind: nvTextHighlightsResKind));
  }

  /// Root slot index, or `-1` before the first published frame.
  int get root => s.indexOf(rootNodeId);

  /// Visit marks for one recursive walk over this frame: [reuse] (re-armed in O(1), no
  /// allocation once sized) or a fresh one.
  NvTreeWalk walk([NvTreeWalk? reuse]) => (reuse ?? NvTreeWalk()).._begin(s.nodeCapacity);

  /// Published (pre-scroll) rect of [index].
  Rect rectOf(int index) => Rect.fromLTWH(s.x(index), s.y(index), s.width(index), s.height(index));

  /// Scroll shift [index] applies to its children.
  Offset scrollShift(int index) {
    final (x, y) = s.scrollShift(index);
    return Offset(x, y);
  }

  /// CSS `position: sticky` delta `(dx, dy)` for slot [index] (O(1) zero-alloc on non-sticky).
  Offset stickyOffset(int index) {
    final (dx, dy) = nvComputeSceneStickyOffset(s, layout, visual, scroll, index);
    return (dx == 0.0 && dy == 0.0) ? Offset.zero : Offset(dx, dy);
  }

  bool isSticky(int index) => nvIsStickyNode(s, layout, index);

  /// On-screen rect of [index]: its published rect minus every ancestor's scroll shift plus self
  /// and ancestor sticky deltas, re-based onto the viewport origin of any hoisted top-layer root.
  Rect visualRect(int index) {
    final ov = s.overlays..resolveVisualOffset(index);
    var stx = 0.0, sty = 0.0;
    var cur = index;
    for (var step = 0; step < 512 && cur > 0; step++) {
      final (dx, dy) = nvComputeSceneStickyOffset(s, layout, visual, scroll, cur);
      stx += dx;
      sty += dy;
      if (isTopLayerRoot(cur)) break;
      final p = s.parentId(cur);
      if (p == 0) break;
      cur = s.indexOf(p);
    }
    return rectOf(index).shift(Offset(ov.visualDx + stx, ov.visualDy + sty));
  }

  /// `true` when [index] is a top-layer root: open overlays paint in their own pass; closed ones
  /// (`HIDDEN`) stay alive in the runtime but are omitted from paint, hit-testing, and semantics.
  bool isTopLayerRoot(int index) => s.overlays.topLayerState(s.nodeId(index)) != nvTopLayerStateNone;

  /// Effectively `display: none`: the runtime's `box_kinds` fact (the full cascade incl. `show_on`,
  /// `@media`, `@container`, state rules, a closed overlay), never the raw `layout.display` row.
  bool isDisplayNone(int index) => s.facts.boxKindsAt(index) == nvBoxKindNone;

  bool isDisplayContents(int index) => index > 0 && s.facts.boxKindsAt(index) == nvBoxKindContents;

  bool effectiveIsRtl(int index) => index >= 0 && s.facts.layoutDirectionAt(index) == nvLayoutDirRtl;

  /// `Visual.overflow_x / overflow_y` clips children.
  bool clipsChildren(int index) {
    final row = s.rowOf(visual, index);
    return row >= 0 &&
        (visual!.enumValue(row, VisualTable.overflowX) != NvOverflow.visible ||
            visual!.enumValue(row, VisualTable.overflowY) != NvOverflow.visible);
  }

  bool isScrollContainer(int index) => s.rowOf(scroll, index) >= 0;

  int scrollAxes(int index) {
    final sr = s.rowOf(scroll, index);
    return sr >= 0 ? scroll!.enumValue(sr, ScrollTable.axes) : NvScrollAxes.vertical;
  }

  bool scrollPaging(int index) {
    final sr = s.rowOf(scroll, index);
    return sr >= 0 && scroll!.boolean(sr, ScrollTable.paging);
  }

  int scrollSnapAxis(int index) {
    final sr = s.rowOf(scroll, index);
    return sr >= 0 ? scroll!.enumValue(sr, ScrollTable.scrollSnapAxis) : NvScrollSnapAxis.none;
  }

  int scrollSnapStrictness(int index) {
    final sr = s.rowOf(scroll, index);
    return sr >= 0 ? scroll!.enumValue(sr, ScrollTable.scrollSnapStrictness) : NvScrollSnapStrictness.proximity;
  }

  ({double top, double right, double bottom, double left}) scrollPadding(int index) {
    final sr = s.rowOf(scroll, index);
    if (sr < 0) return (top: 0.0, right: 0.0, bottom: 0.0, left: 0.0);
    return (
      top: scroll!.u32(sr, ScrollTable.scrollPaddingTop).toDouble(),
      right: scroll!.u32(sr, ScrollTable.scrollPaddingRight).toDouble(),
      bottom: scroll!.u32(sr, ScrollTable.scrollPaddingBottom).toDouble(),
      left: scroll!.u32(sr, ScrollTable.scrollPaddingLeft).toDouble(),
    );
  }

  int scrollSnapAlign(int index) {
    final lr = s.rowOf(layout, index);
    return lr >= 0 ? layout!.enumValue(lr, LayoutTable.scrollSnapAlign) : NvScrollSnapAlign.none;
  }

  int scrollSnapStop(int index) {
    final lr = s.rowOf(layout, index);
    return lr >= 0 ? layout!.enumValue(lr, LayoutTable.scrollSnapStop) : NvScrollSnapStop.normal;
  }

  bool hasScrollSnap(int index) => scrollPaging(index) || scrollSnapAxis(index) != NvScrollSnapAxis.none;

  void forEachSnapChild(int containerIdx, void Function(int childIdx, int align, int stop, int itemIndex) visit) {
    var itemIdx = 0;
    void walk(int parentIdx, int depth) {
      if (depth >= 16) return;
      for (final childId in s.children(parentIdx)) {
        final idx = s.indexOf(childId);
        if (idx <= 0 || !s.isLive(idx) || isDisplayNone(idx)) continue;
        if (isDisplayContents(idx)) {
          walk(idx, depth + 1);
          continue;
        }
        final align = scrollSnapAlign(idx);
        if (align == NvScrollSnapAlign.none) continue;
        visit(idx, align, scrollSnapStop(idx), itemIdx++);
      }
    }
    walk(containerIdx, 0);
  }

  NvSceneScrollSnapResult resolveSceneScrollSnap(
    int containerIdx, {
    required double currentX,
    required double currentY,
    required double projectedX,
    required double projectedY,
  }) {
    final box = rectOf(containerIdx);
    final content = contentSize(containerIdx);
    final vw = box.width, vh = box.height;
    final cw = content.width, ch = content.height;
    final maxX = cw > vw ? cw - vw : 0.0;
    final maxY = ch > vh ? ch - vh : 0.0;
    final curX = currentX.isFinite ? currentX.clamp(0.0, maxX).toDouble() : 0.0;
    final curY = currentY.isFinite ? currentY.clamp(0.0, maxY).toDouble() : 0.0;
    final projX = projectedX.isFinite ? projectedX.clamp(0.0, maxX).toDouble() : curX;
    final projY = projectedY.isFinite ? projectedY.clamp(0.0, maxY).toDouble() : curY;
    final axes = scrollAxes(containerIdx);
    final allowX = axes == NvScrollAxes.horizontal || axes == NvScrollAxes.both;
    final allowY = axes == NvScrollAxes.vertical || axes == NvScrollAxes.both;
    final snapAxis = scrollSnapAxis(containerIdx);

    if (snapAxis == NvScrollSnapAxis.none) {
      if (!scrollPaging(containerIdx)) {
        return (x: projX, y: projY, snappedX: false, snappedY: false, itemIndexPlusOne: 0);
      }
      final p = nvPagingSnapTarget(
        axes: axes, x: projX, y: projY, viewportW: vw, viewportH: vh, contentW: cw, contentH: ch,
      );
      return (x: p.x, y: p.y, snappedX: allowX && vw > 0.0, snappedY: allowY && vh > 0.0, itemIndexPlusOne: 0);
    }

    final strictness = scrollSnapStrictness(containerIdx);
    final pad = scrollPadding(containerIdx);
    final isRtl = effectiveIsRtl(containerIdx);
    final snapX = allowX && (snapAxis == NvScrollSnapAxis.x || snapAxis == NvScrollSnapAxis.both);
    final snapY = allowY && (snapAxis == NvScrollSnapAxis.y || snapAxis == NvScrollSnapAxis.both);

    var outX = projX, outY = projY;
    NvItemSnapAxisResult? resX;
    NvItemSnapAxisResult? resY;

    if (snapX && vw > 0.0) {
      resX = nvResolveItemSnapAxis(
        NvItemSnapAxisParams(
          currentOffset: curX,
          projectedOffset: projX,
          velocity: projX - curX,
          viewport: vw,
          minOffset: 0.0,
          maxOffset: maxX,
          padStart: pad.left,
          padEnd: pad.right,
          strictness: strictness,
          isRtl: isRtl,
        ),
        (emit) => forEachSnapChild(containerIdx, (cidx, align, stop, itemIdx) {
          final cr = rectOf(cidx);
          emit((start: cr.left - box.left, extent: cr.width, align: align, stop: stop, index: itemIdx));
        }),
      );
      if (resX != null) outX = resX.offset;
    }

    if (snapY && vh > 0.0) {
      resY = nvResolveItemSnapAxis(
        NvItemSnapAxisParams(
          currentOffset: curY,
          projectedOffset: projY,
          velocity: projY - curY,
          viewport: vh,
          minOffset: 0.0,
          maxOffset: maxY,
          padStart: pad.top,
          padEnd: pad.bottom,
          strictness: strictness,
          isRtl: false,
        ),
        (emit) => forEachSnapChild(containerIdx, (cidx, align, stop, itemIdx) {
          final cr = rectOf(cidx);
          emit((start: cr.top - box.top, extent: cr.height, align: align, stop: stop, index: itemIdx));
        }),
      );
      if (resY != null) outY = resY.offset;
    }

    final int idxPlusOne;
    if (resX != null && (resY == null || (projX - curX).abs() >= (projY - curY).abs())) {
      idxPlusOne = resX.itemIndex + 1;
    } else if (resY != null) {
      idxPlusOne = resY.itemIndex + 1;
    } else {
      idxPlusOne = 0;
    }
    return (x: outX, y: outY, snappedX: resX != null, snappedY: resY != null, itemIndexPlusOne: idxPlusOne);
  }

  bool wantsScrollSnap(int index) {
    final sr = s.rowOf(scroll, index);
    return sr >= 0 && (scroll!.eventMask(sr, ScrollTable.eventsWord) & NvScrollEventSet.snap) != 0;
  }

  bool wantsScrollPrepare(int index) {
    final sr = s.rowOf(scroll, index);
    return sr >= 0 && (scroll!.eventMask(sr, ScrollTable.eventsWord) & NvScrollEventSet.prepare) != 0;
  }

  int scrollRequestedSeq(int index) {
    final sr = s.rowOf(scroll, index);
    return sr >= 0 ? scroll!.u32(sr, ScrollTable.requestedScrollSeq) : 0;
  }

  /// First non-null [probe] result over [index] and its live ancestors (nearest first), bounded
  /// by node capacity so a corrupt parent chain cannot hang the walk; `null` when none answers.
  T? inherited<T extends Object>(int index, T? Function(int index) probe) {
    var cur = index, depth = 0;
    while (cur > 0 && cur < s.nodeCapacity && s.isLive(cur) && depth < s.nodeCapacity) {
      final hit = probe(cur);
      if (hit != null) return hit;
      final pid = s.parentId(cur);
      if (pid == 0) break;
      final next = s.indexOf(pid);
      if (next <= 0 || next == cur) break;
      cur = next;
      depth++;
    }
    return null;
  }

  /// `true` when [index] or any live ancestor carries `Interaction.disabled == true`.
  bool isSubtreeDisabled(int index) {
    final inter = interaction;
    if (inter == null) return false;
    return inherited(index, (i) {
          final r = s.rowOf(inter, i);
          return r >= 0 && inter.boolean(r, InteractionTable.disabled) ? true : null;
        }) ??
        false;
  }

  /// `true` when the nearest explicit `Interaction.pointerEvents` on [index] or an ancestor is
  /// [NvPointerEvents.none].
  bool isPointerEventsNone(int index) {
    final inter = interaction;
    if (inter == null) return false;
    final pe = inherited(index, (i) {
      final r = s.rowOf(inter, i);
      return r >= 0 ? inter.optEnumValue(r, InteractionTable.pointerEvents) : null;
    });
    return pe == NvPointerEvents.none;
  }

  /// Nearest explicit [NvColorSchemeHint.light] / [NvColorSchemeHint.dark] `Visual.colorScheme`
  /// on [index] or an ancestor, else [NvColorSchemeHint.auto].
  int inheritedColorScheme(int index) {
    final v = visual;
    if (v == null) return NvColorSchemeHint.auto;
    return inherited(index, (i) {
          final r = s.rowOf(v, i);
          if (r < 0) return null;
          final cs = v.enumValue(r, VisualTable.colorScheme);
          return cs == NvColorSchemeHint.dark || cs == NvColorSchemeHint.light ? cs : null;
        }) ??
        NvColorSchemeHint.auto;
  }

  /// `true` when [index] owns at least one non-`display: none`, non-inline, non-hoisted child:
  /// leaf controls defer to their authored children instead of drawing their own content.
  bool hasVisualChildren(int index) {
    for (final childId in s.children(index)) {
      final child = s.indexOf(childId);
      if (child > 0 &&
          !s.isInline(child) &&
          !isDisplayNone(child) &&
          s.overlays.topLayerState(childId) != nvTopLayerStateHoisted) {
        return true;
      }
    }
    return false;
  }

  /// Node-own `Accessibility.label` / `Accessibility.hint` / `Accessibility.role` of [index]
  /// (empty strings and `null` role when absent).
  ({String label, String hint, int? role}) accessibilityText(int index) {
    final a11y = s.findTable(AccessibilityTable.key);
    final r = s.rowOf(a11y, index);
    if (r < 0) return (label: '', hint: '', role: null);
    return (
      label: s.str(a11y!, r, AccessibilityTable.label),
      hint: s.str(a11y, r, AccessibilityTable.hint),
      role: a11y.optEnumValue(r, AccessibilityTable.role),
    );
  }

  /// `Interaction` listener bitmask (`NvInteractionEventSet`) of [index] (`0` when absent or disabled).
  int eventMask(int index) {
    final row = s.rowOf(interaction, index);
    if (row < 0 || interaction!.boolean(row, InteractionTable.disabled)) {
      return 0;
    }
    return interaction!.eventMask(row, InteractionTable.eventsWord);
  }

  /// Live non-inline box child slot indices of [index] in paint order (stable `z_index` sort),
  /// descending through inline span wrappers so embedded widget boxes (`Display::InlineBlock`)
  /// inside paragraph roots paint, hit-test, and expose accessibility semantics.
  List<int> paintOrder(int index) {
    final rootIds = s.children(index);
    if (rootIds.isEmpty) return const <int>[];
    final out = <int>[];
    var anyRank = false;
    final stack = <List<int>>[rootIds];
    while (stack.isNotEmpty) {
      for (final id in stack.removeLast()) {
        final i = s.indexOf(id);
        if (i <= 0 || isTopLayerRoot(i)) continue;
        if (s.isInline(i)) {
          if (stack.length < 64) {
            final nested = s.children(i);
            if (nested.isNotEmpty) stack.add(nested);
          }
          continue;
        }
        out.add(i);
        anyRank = anyRank || zIndex(i) != 0 || isSticky(i);
      }
    }
    if (anyRank && out.length > 1) {
      int rankOf(int slot) {
        final z = zIndex(slot);
        return (z << 1) | (z == 0 && isSticky(slot) ? 1 : 0);
      }

      final order = List<int>.generate(out.length, (i) => i);
      order.sort((a, b) {
        final r = rankOf(out[a]).compareTo(rankOf(out[b]));
        return r != 0 ? r : a.compareTo(b);
      });
      return [for (final i in order) out[i]];
    }
    return out;
  }

  int zIndex(int index) {
    final row = s.rowOf(visual, index);
    return row < 0 ? 0 : (visual!.optI32(row, VisualTable.zIndex) ?? 0);
  }

  /// Deepest node under [point] (surface coordinates) for which [accept] holds, honoring
  /// top-layer overlay z-order, modal/scrim isolation, `display: none`, child clipping, scroll
  /// shifts, and reverse paint order.
  int? deepestAt(Offset point, bool Function(int index) accept, {NvTreeWalk? walk}) {
    final w = this.walk(walk);
    final ov = s.overlays;
    for (var k = ov.count - 1; k >= 0; k--) {
      final ovIdx = s.indexOf(ov.nodeId(k));
      final hit = _deepestAt(w, ovIdx, point, _hoistShift(ovIdx, k), accept);
      if (hit != null) {
        return hit;
      }
      if (_overlayRect(k).contains(point) || ov.isModal(k) || ov.hasBackdropScrim(k)) {
        return null;
      }
    }
    final r = root;
    return r < 0 ? null : _deepestAt(w, r, point, Offset.zero, accept);
  }

  /// `true` when [point] lands on a modal or scrim backdrop that blocks background scroll.
  bool isBlockedByModalBackdrop(Offset point, {NvTreeWalk? walk}) {
    final ov = s.overlays;
    for (var k = ov.count - 1; k >= 0; k--) {
      final ovIdx = s.indexOf(ov.nodeId(k));
      if (_overlayRect(k).contains(point) ||
          _deepestAt(this.walk(walk), ovIdx, point, _hoistShift(ovIdx, k), (_) => true) != null) {
        return false;
      }
      if (ov.isModal(k) || ov.hasBackdropScrim(k)) {
        return true;
      }
    }
    return false;
  }

  /// Offset from open overlay `k`'s viewport box to its root [ovIdx]'s published rect.
  Offset _hoistShift(int ovIdx, int k) => Offset(s.x(ovIdx) - s.overlays.x(k), s.y(ovIdx) - s.overlays.y(k));

  Rect _overlayRect(int k) {
    final ov = s.overlays;
    return Rect.fromLTWH(ov.x(k), ov.y(k), ov.width(k), ov.height(k));
  }

  /// `true` when no active `nv.res.box_shape` in `Visual` column [col] (`clipPath` /
  /// `borderShape`) is attached to [index] or [localPoint] lies inside it.
  bool _boxShapeContains(int index, FieldSpec col, Rect rect, Offset localPoint) {
    final res = resources;
    final resolver = boxShapes;
    if (res == null || resolver == null) return true;
    final vr = s.rowOf(visual, index);
    final bytes = vr < 0 ? null : nvVisualBoxShapeBytes(res, visual!, vr, col);
    if (bytes == null) return true;
    return resolver.containsPoint(bytes, localPoint.dx - rect.left, localPoint.dy - rect.top, rect.width, rect.height);
  }

  /// `true` when no active `Visual.maskImage` cutout (`nvMaskImageTagCutout`) excludes
  /// [localPoint] on [index] (outside [rect] when `clip_to_box` is set, or inside any cutout hole).
  bool _cutoutMaskAllows(int index, Rect rect, Offset localPoint) {
    final res = resources;
    if (res == null) return true;
    final vr = s.rowOf(visual, index);
    if (vr < 0) return true;
    final id = visual!.resource(vr, VisualTable.maskImage);
    if (id == 0) return true;
    final bytes = res.payload(id, expectedKind: VisualTable.maskImageResourceKind);
    if (bytes == null) return true;
    final mask = NvMaskImageView.tryDecode(bytes);
    if (mask == null || mask.tag != nvMaskImageTagCutout) return true;
    final clipToBox = (mask.cutoutFlags & nvMaskCutoutFlagClipToBox) != 0;
    if (clipToBox && !rect.contains(localPoint)) return false;
    final resolver = boxShapes;
    if (resolver == null || rect.width <= 0.0 || rect.height <= 0.0) return true;
    final lx = localPoint.dx - rect.left;
    final ly = localPoint.dy - rect.top;
    for (var i = 0; i < mask.cutoutCount; i++) {
      final shapeBytes = mask.cutoutShapeBytes(i);
      if (shapeBytes.isEmpty) continue;
      if (resolver.containsPoint(shapeBytes, lx, ly, rect.width, rect.height)) return false;
    }
    return true;
  }

  int? _deepestAt(NvTreeWalk w, int index, Offset point, Offset shift, bool Function(int index) accept,
      {Float64List? parentMat3D}) {
    if (!w.enter(index) || isDisplayNone(index)) {
      return null;
    }
    final nodeShift = shift - stickyOffset(index);
    final rect = rectOf(index).shift(-nodeShift);
    final tr = s.rowOf(transform, index);
    final hasOwn3D = tr >= 0 && nvTransformHas3D(transform!, tr);
    final scopeHas3D = parentMat3D != null || hasOwn3D;
    Offset? localPoint;
    Float64List? childMat3D;
    var ownBackfaceCulled = false;
    if (scopeHas3D) {
      final pMat = parentMat3D ?? nvMat4Identity();
      final ownHasOps = tr >= 0 && nvTransformHasOps(transform!, tr);
      final ownLocal = ownHasOps ? nvSurfaceTransformMatrix3D(transform!, tr, rect) : nvMat4Identity();
      final ownMat = ownHasOps ? nvMat4Mul(pMat, ownLocal) : pMat;
      final preserve3D = tr >= 0 && nvTransformPreserve3D(transform!, tr);
      ownBackfaceCulled = tr >= 0 && nvTransformBackfaceHidden(transform!, tr) &&
          nvMat4IsBackface(ownMat, rect.center.dx, rect.center.dy);
      if (ownBackfaceCulled && !preserve3D) return null;
      localPoint = nvMat4Unproject2D(ownMat, point);
      if (localPoint == null && !preserve3D) return null;
      var cm = preserve3D ? ownMat : nvMat4FlattenZ(ownMat);
      final childPersp = tr >= 0 ? nvChildPerspectiveMatrix(transform!, tr, rect) : null;
      if (childPersp != null) cm = nvMat4Mul(cm, childPersp);
      childMat3D = cm;
    } else {
      localPoint = tr >= 0 ? nvInverseTransformPoint(transform!, tr, rect, point) : point;
      if (localPoint == null) return null;
    }
    if (localPoint != null &&
        (!_boxShapeContains(index, VisualTable.clipPath, rect, localPoint) ||
            !_cutoutMaskAllows(index, rect, localPoint))) {
      return null;
    }
    final inside = !ownBackfaceCulled && localPoint != null && rect.contains(localPoint) &&
        _boxShapeContains(index, VisualTable.borderShape, rect, localPoint);
    if (!inside && clipsChildren(index)) {
      return null;
    }
    final kids = paintOrder(index);
    final childShift = nodeShift + scrollShift(index);
    final nextPoint = scopeHas3D ? point : localPoint!;
    for (var i = kids.length - 1; i >= 0; i--) {
      final hit = _deepestAt(w, kids[i], nextPoint, childShift, accept, parentMat3D: childMat3D);
      if (hit != null) {
        return hit;
      }
    }
    return inside && accept(index) ? index : null;
  }

  /// Extent of [index]'s children (or virtualized scroll totals) measured from its own origin.
  Size contentSize(int index) {
    final box = rectOf(index);
    var w = box.width, h = box.height;
    for (final child in paintOrder(index)) {
      final r = rectOf(child);
      w = r.right - box.left > w ? r.right - box.left : w;
      h = r.bottom - box.top > h ? r.bottom - box.top : h;
    }
    final sr = s.rowOf(scroll, index);
    if (sr >= 0) {
      final vw = scroll!.optF32(sr, ScrollTable.virtualTotalWidth);
      if (vw != null && vw.isFinite && vw > w) w = vw;
      final vh = scroll!.optF32(sr, ScrollTable.virtualTotalHeight);
      if (vh != null && vh.isFinite && vh > h) h = vh;
    }
    return Size(w, h);
  }
}
