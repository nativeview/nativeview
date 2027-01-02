part of 'canvas_controller.dart';

final class _SelItem {
  int index;
  int areaId;
  NvSelectableTextNode node;
  Rect rect;
  NvTextStyle style;
  TextDirection dir;
  int whiteSpace;
  List<NvRunKey>? runKeys;
  _SelItem(this.index, this.areaId, this.node, this.rect, this.style, this.dir, this.whiteSpace, [this.runKeys]);
}

final class _CanvasSelectionBox {
  final NvCanvasTextSelection selection = NvCanvasTextSelection();
  final List<NvSelectableTextNode> allNodes = <NvSelectableTextNode>[];
  final List<_SelItem> allItems = <_SelItem>[];
  final List<NvSelectableTextNode> nodes = <NvSelectableTextNode>[];
  final List<_SelItem> items = <_SelItem>[];
  final Map<Object, TextPainter> painters = <Object, TextPainter>{};
  final Set<Object> usedPainters = <Object>{};
  final List<int> scrollIndices = <int>[];
  final List<double> scrollOffsets = <double>[];
  final Map<int, (int startByte, int endByte, int flags)> activeSpans = <int, (int, int, int)>{};
  int activeAreaId = 0;
  int cachedEpoch = -1;
  Key64 cachedFrameId = const Key64(0, 0);
  Key64 cachedTextEpoch = const Key64(0, 0);
  Key64 cachedParaEpoch = const Key64(0, 0);
  int cachedScrollCount = -1;
  int cachedFilteredArea = -1;

  bool scrollOffsetsChanged(SceneReader s) {
    if (s.scrollCount != cachedScrollCount) return true;
    for (var i = 0; i < scrollIndices.length; i++) {
      final (sx, sy) = s.scrollShift(scrollIndices[i]);
      if (sx != scrollOffsets[i * 2] || sy != scrollOffsets[i * 2 + 1]) return true;
    }
    return false;
  }

  void disposeAllPainters() {
    for (final tp in painters.values) { tp.dispose(); }
    painters.clear();
  }

  void rebuildActiveSpans() {
    activeSpans.clear();
    if (!selection.isActive) return;
    selection.forEachSelectedSpan(nodes, (id, s, e, f) => activeSpans[id] = (s, e, f));
  }

  void rebuildScoped(int areaId) {
    if (cachedFilteredArea == areaId) return;
    items.clear();
    nodes.clear();
    for (final it in allItems) {
      if (it.areaId == areaId) {
        items.add(it);
        nodes.add(it.node);
      }
    }
    cachedFilteredArea = areaId;
    rebuildActiveSpans();
  }

  void prunePainters() {
    if (painters.length <= usedPainters.length) return;
    painters.removeWhere((k, tp) {
      if (usedPainters.contains(k)) return false;
      tp.dispose();
      return true;
    });
  }
}

final Expando<_CanvasSelectionBox> _canvasSelectionBox = Expando<_CanvasSelectionBox>('nvCanvasSelection');

/// Multi-node canvas text drag-to-select, multi-click, touch handle drag, keyboard extension
/// (`Shift+Arrow*`, `Cmd/Ctrl+A`, `Cmd/Ctrl+C`, `Escape`), and clipboard copy on [NvCanvasController].
extension NvCanvasSelection on NvCanvasController {
  _CanvasSelectionBox get _selBox => _canvasSelectionBox[this] ??= _CanvasSelectionBox();

  /// Live multi-node canvas text selection state shared with [NvScenePainter] and [NvCanvasView].
  NvCanvasTextSelection get canvasSelection => _selBox.selection;

  /// Reconciles cached selection state inside an already-borrowed [NvSceneTree] (never re-enters `withScene`).
  void reconcileSelectionInTree(NvSceneTree tree) {
    final box = _canvasSelectionBox[this];
    if (box == null) return;
    _ensureCollectedInTree(tree, box, areaId: box.activeAreaId);
  }

  /// Reconciles cached selection state against newly absorbed frames/epochs before paint.
  void _reconcileSelectionOnFrame() {
    final box = _canvasSelectionBox[this];
    if (box == null) return;
    _ensureCollected(box, areaId: box.activeAreaId);
  }

  /// Disposes cached selection `TextPainter`s and releases the `Expando` box on controller teardown.
  void _disposeSelection() {
    final box = _canvasSelectionBox[this];
    if (box == null) return;
    box.disposeAllPainters();
    box.selection.clear();
    _canvasSelectionBox[this] = null;
  }

  /// Pure O(1) lookup of the live selection highlight span for [nodeId] during paint (never re-enters `withScene`).
  NvTextHighlightSpan? liveSelectionSpanFor(int nodeId, bool dark) {
    final box = _canvasSelectionBox[this];
    if (box == null) return null;
    final entry = box.activeSpans[nodeId];
    if (entry == null) return null;
    return NvTextHighlightSpan(
      startByte: entry.$1,
      endByte: entry.$2,
      kind: nvTextHighlightKindSelection,
      flags: entry.$3 | (dark ? nvTextHighlightFlagDarkScheme : 0),
    );
  }

  List<_SelItem> _ensureCollected(_CanvasSelectionBox box, {required int areaId}) {
    withTree((t) => _ensureCollectedInTree(t, box, areaId: areaId));
    return box.items;
  }

  void _ensureCollectedInTree(NvSceneTree t, _CanvasSelectionBox box, {required int areaId}) {
    _collectSceneInTree(t, box);
    box.rebuildScoped(box.cachedEpoch == -1 ? areaId : (areaId == box.activeAreaId ? box.activeAreaId : areaId));
  }

  void _collectSceneInTree(NvSceneTree t, _CanvasSelectionBox box) {
      final s = t.s;
      final epoch = s.sceneEpoch;
      final epochChanged = box.cachedEpoch != epoch;
      if (epochChanged) {
        box.selection.clear();
        box.activeSpans.clear();
        box.activeAreaId = 0;
        box.disposeAllPainters();
      } else if (box.cachedFrameId == s.frameId &&
          box.cachedTextEpoch == s.textSlabEpoch &&
          box.cachedParaEpoch == s.paragraphEpoch &&
          !box.scrollOffsetsChanged(s)) {
        return;
      }
      box.allItems.clear();
      box.allNodes.clear();
      box.scrollIndices.clear();
      box.scrollOffsets.clear();
      box.cachedFilteredArea = -1;
      final root = t.root;
      if (root < 0) {
        box.items.clear();
        box.nodes.clear();
        box.activeSpans.clear();
        box.cachedEpoch = epoch;
        box.cachedFrameId = s.frameId;
        box.cachedTextEpoch = s.textSlabEpoch;
        box.cachedParaEpoch = s.paragraphEpoch;
        box.cachedScrollCount = s.scrollCount;
        return;
      }
      final textTbl = s.findTable(TextTable.key);
      final typoTbl = s.findTable(TypographyTable.key);
      final dbgTbl = s.findTable(DebugIdTable.key);
      final visTbl = s.findTable(VisualTable.key);
      final scrollTbl = s.findTable(ScrollTable.key);
      final walk = t.walk();
      void visit(int idx, NvTextStyle inherited, int inheritedWs, int curArea) {
        if (!walk.enter(idx) || t.isDisplayNone(idx)) return;
        final (sx, sy) = s.scrollShift(idx);
        if ((scrollTbl != null && s.rowOf(scrollTbl, idx) >= 0) || sx != 0.0 || sy != 0.0) {
          box.scrollIndices.add(idx);
          box.scrollOffsets..add(sx)..add(sy);
        }
        var nextArea = curArea;
        if (dbgTbl != null) {
          final dr = t.s.rowOf(dbgTbl, idx);
          if (dr >= 0 && t.s.str(dbgTbl, dr, DebugIdTable.slot) == 'selection-area') {
            nextArea = t.s.nodeId(idx);
          }
        }
        final style = inherited.resolve(t.s, typoTbl, idx, resources: resources);
        var ws = inheritedWs;
        if (typoTbl != null) {
          final tr = t.s.rowOf(typoTbl, idx);
          if (tr >= 0 && typoTbl.isExplicit(tr, TypographyTable.whiteSpace)) {
            ws = typoTbl.enumValue(tr, TypographyTable.whiteSpace);
          }
        }
        var rect = t.visualRect(idx);
        if (visTbl != null) {
          final vr = t.s.rowOf(visTbl, idx);
          if (vr >= 0) {
            final bw = visTbl.f32(vr, VisualTable.borderWidth);
            if (bw > 0) rect = rect.deflate(bw);
          }
        }
        if (t.s.paragraphSlot(idx) case final pSlot when pSlot >= 0) {
          final txt = t.s.paragraphText(pSlot);
          if (txt.isNotEmpty) {
            final span = t.s.paragraphSpan(pSlot);
            final dir = span.baseDirection == baseDirRtl ? TextDirection.rtl : TextDirection.ltr;
            final runs = t.s.paragraphRuns(pSlot);
            List<NvRunKey>? runKeys;
            if (runs.length > 1) {
              runKeys = <NvRunKey>[
                for (final r in runs)
                  if (t.s.runText(pSlot, r) case final rt when rt.isNotEmpty)
                    nvRunKey(rt, r, nvResolveTextRes(r.fontFamily, resources) ?? '',
                        fallbackSize: style.fontSize, fallbackFamily: style.fontFamily,
                        variations: nvDecodeFontSettings(r.fontVariations, resources),
                        features: nvDecodeFontSettings(r.fontFeatures, resources, features: true)),
              ];
            }
            final node = NvSelectableTextNode(nodeId: t.s.nodeId(idx), text: txt, userSelect: style.userSelect);
            box.allNodes.add(node);
            box.allItems.add(_SelItem(idx, nextArea, node, rect, style, dir, span.whiteSpace, runKeys));
          }
          return;
        }
        if (t.s.rowOf(textTbl, idx) case final tr when tr >= 0) {
          final txt = style.applyTextTransform(t.s.str(textTbl!, tr, TextTable.text));
          if (txt.isNotEmpty) {
            final node = NvSelectableTextNode(nodeId: t.s.nodeId(idx), text: txt, userSelect: style.userSelect);
            box.allNodes.add(node);
            box.allItems.add(_SelItem(idx, nextArea, node, rect, style, TextDirection.ltr, ws));
          }
        }
        for (final c in t.paintOrder(idx)) { visit(c, style, ws, nextArea); }
      }
      visit(root, NvTextStyle(fontFamily: defaultFontFamily), NvWhiteSpace.normal, 0);
      box.cachedEpoch = epoch;
      box.cachedFrameId = s.frameId;
      box.cachedTextEpoch = s.textSlabEpoch;
      box.cachedParaEpoch = s.paragraphEpoch;
      box.cachedScrollCount = s.scrollCount;
  }

  TextPainter _cachedSelectionPainter(_CanvasSelectionBox box, _SelItem item, double dpr) {
    final maxLines = item.style.maxLines == 0 ? null : item.style.maxLines;
    final width = item.rect.width > 0 ? item.rect.width : double.infinity;
    final Object key = (item.runKeys != null && item.runKeys!.isNotEmpty)
        ? (NvParagraphKey(item.runKeys!, item.style.flutterAlign, item.dir, maxLines, width, whiteSpace: item.whiteSpace), dpr)
        : (item.node.nodeId, item.node.text, item.style, width, maxLines, item.whiteSpace, dpr);
    box.usedPainters.add(key);
    final existing = box.painters[key];
    if (existing != null) return existing;
    final tp = (item.runKeys != null && item.runKeys!.isNotEmpty)
        ? nvParagraphPainter(item.runKeys!, align: item.style.flutterAlign, textDirection: item.dir, maxLines: maxLines)
        : TextPainter(
            text: TextSpan(text: item.node.text, style: item.style.toTextStyle(resources: resources)),
            textAlign: item.style.flutterAlign,
            textDirection: item.dir,
            maxLines: maxLines,
          );
    final laid = nvLayoutInBox(tp, width, dpr, whiteSpace: item.whiteSpace);
    box.painters[key] = laid;
    return laid;
  }

  /// Handles canvas pointer down/move/up for area-scoped drag-to-select & touch handle dragging.
  bool handleSelectionPointer(
    NvInteractionEvent kind,
    Offset point, {
    required int timestampUs,
    required bool isTouch,
    bool shiftExtend = false,
    double devicePixelRatio = 1.0,
  }) {
    if (isDisposed) return false;
    final box = _selBox;
    final dpr = devicePixelRatio > 0 ? devicePixelRatio : 1.0;
    box.usedPainters.clear();
    var items = _ensureCollected(box, areaId: box.activeAreaId);
    (int, int)? hitText(List<_SelItem> list, Offset pt) {
      for (var i = list.length - 1; i >= 0; i--) {
        final item = list[i];
        if (!item.rect.contains(pt)) continue;
        final tp = _cachedSelectionPainter(box, item, dpr);
        return (i, tp.getPositionForOffset(pt - item.rect.topLeft).offset);
      }
      return null;
    }
    var changed = false;
    if (kind == NvInteractionEvent.pointerDown) {
      var hitHandle = false;
      if ((isTouch || box.selection.touchHandles) && box.selection.isActive) {
        for (final item in items) {
          final entry = box.activeSpans[item.node.nodeId];
          if (entry == null) continue;
          final showStart = (entry.$3 & nvTextHighlightFlagStartHandle) != 0;
          final showEnd = (entry.$3 & nvTextHighlightFlagEndHandle) != 0;
          if (!showStart && !showEnd) continue;
          final tp = _cachedSelectionPainter(box, item, dpr);
          final u16s = nvUtf8ByteToUtf16Index(item.node.text, entry.$1);
          final u16e = nvUtf8ByteToUtf16Index(item.node.text, entry.$2);
          final boxes = tp.getBoxesForSelection(TextSelection(baseOffset: u16s, extentOffset: u16e));
          if (boxes.isNotEmpty) {
            final sc = tp.getOffsetForCaret(TextPosition(offset: u16s), Rect.zero);
            final ec = tp.getOffsetForCaret(TextPosition(offset: u16e), Rect.zero);
            final sh = nvComputeSelectionHandlesAt(
              startX: sc.dx, startTop: boxes.first.top, startBottom: boxes.first.bottom, startRtl: boxes.first.direction == TextDirection.rtl,
              endX: ec.dx, endTop: boxes.last.top, endBottom: boxes.last.bottom, endRtl: boxes.last.direction == TextDirection.rtl,
              showStart: showStart, showEnd: showEnd,
            );
            final lx = point.dx - item.rect.left, ly = point.dy - item.rect.top;
            if (sh.start case final h? when nvHitTestSelectionHandle(h, lx, ly)) {
              changed = box.selection.beginHandleDrag(box.nodes, isStart: true, offsetX: lx - h.x, offsetY: ly - (h.topY + h.bottomY) * 0.5);
              hitHandle = true;
            } else if (sh.end case final h? when nvHitTestSelectionHandle(h, lx, ly)) {
              changed = box.selection.beginHandleDrag(box.nodes, isStart: false, offsetX: lx - h.x, offsetY: ly - (h.topY + h.bottomY) * 0.5);
              hitHandle = true;
            }
          }
          if (hitHandle) break;
        }
      }
      if (!hitHandle) {
        final allHit = hitText(box.allItems, point);
        if (allHit != null) {
          final targetArea = box.allItems[allHit.$1].areaId;
          final scopeChanged = targetArea != box.activeAreaId;
          if (scopeChanged && box.selection.isActive) {
            box.selection.clear();
            changed = true;
          }
          box.activeAreaId = targetArea;
          items = _ensureCollected(box, areaId: targetArea);
          final scopedHit = hitText(items, point);
          if (scopedHit != null) {
            changed = box.selection.beginPress(box.nodes, scopedHit.$1, scopedHit.$2,
                timestampUs: timestampUs, x: point.dx, y: point.dy, isTouch: isTouch, shiftExtend: shiftExtend && !scopeChanged) || changed;
          }
        } else if (box.selection.isActive) {
          box.selection.clear();
          changed = true;
        }
      }
    } else if (kind == NvInteractionEvent.pointerMove) {
      final (ax, ay) = box.selection.adjustDragPoint(point.dx, point.dy);
      final hit = hitText(items, Offset(ax, ay));
      if (hit != null) changed = box.selection.updateDrag(box.nodes, hit.$1, hit.$2);
    } else {
      box.selection.endDrag();
    }
    box.prunePainters();
    if (changed) {
      box.rebuildActiveSpans();
      _canvasNotifiers[this]?.call();
    }
    return changed;
  }

  /// Handles `Cmd/Ctrl+A`, `Cmd/Ctrl+C` (clipboard copy), `Shift+Arrow*`, `Shift+Home/End`,
  /// and `Escape` for area-scoped canvas text selection.
  bool handleSelectionKey(String key, int modifiers) {
    if (isDisposed) return false;
    final box = _selBox;
    _ensureCollected(box, areaId: box.activeAreaId);
    final primary = (modifiers & (nvEventFlagModCtrl | nvEventFlagModMeta)) != 0;
    final shift = (modifiers & nvEventFlagModShift) != 0;
    if (primary && (key == 'a' || key == 'A')) {
      if (box.selection.selectAll(box.nodes)) { box.rebuildActiveSpans(); _canvasNotifiers[this]?.call(); return true; }
      return false;
    }
    if (primary && (key == 'c' || key == 'C') && box.selection.isActive) {
      final text = box.selection.selectedText(box.nodes);
      if (text.isNotEmpty) { unawaited(Clipboard.setData(ClipboardData(text: text))); return true; }
    }
    if (key == closeKeyEscape && box.selection.isActive) {
      box.selection.clear(); box.rebuildActiveSpans(); _canvasNotifiers[this]?.call(); return true;
    }
    if (shift && box.selection.hasAnchor && box.selection.extendShiftKey(box.nodes, key)) {
      box.rebuildActiveSpans(); _canvasNotifiers[this]?.call(); return true;
    }
    return false;
  }
}
