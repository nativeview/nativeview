part of 'scene_painter.dart';

/// Selection and find-in-page highlight + touch drag handle painting helpers for [NvScenePainter].
extension _NvScenePainterSelection on NvScenePainter {
  List<NvTextHighlightSpan> _highlightsForNode(int index) {
    final base = _tree.textHighlightsOf(index);
    final liveFn = liveSelectionResolver;
    if (liveFn == null) return base;
    final dark = _tree.inheritedColorScheme(index) == NvColorSchemeHint.dark;
    final live = liveFn(_tree.s.nodeId(index), dark);
    if (live == null) return base;
    if (base.isEmpty) return <NvTextHighlightSpan>[live];
    return <NvTextHighlightSpan>[...base, live];
  }

  List<(NvSelectionHandleGeom, int)> _paintHighlightRects(
    TextPainter painter,
    Rect rect,
    String text,
    List<NvTextHighlightSpan> spans, {
    required bool dark,
  }) {
    if (spans.isEmpty || text.isEmpty) return const <(NvSelectionHandleGeom, int)>[];
    final handles = <(NvSelectionHandleGeom, int)>[];
    for (final pass in const <int>[
      nvTextHighlightKindFindPassive,
      nvTextHighlightKindFindActive,
      nvTextHighlightKindSelection,
    ]) {
      for (final hl in spans) {
        if (hl.kind != pass || hl.startByte >= hl.endByte) continue;
        final u16s = nvUtf8ByteToUtf16Index(text, hl.startByte);
        final u16e = nvUtf8ByteToUtf16Index(text, hl.endByte);
        if (u16s >= u16e) continue;
        final boxes = painter.getBoxesForSelection(
          TextSelection(baseOffset: u16s, extentOffset: u16e),
          boxHeightStyle: ui.BoxHeightStyle.max,
          boxWidthStyle: ui.BoxWidthStyle.tight,
        );
        if (boxes.isEmpty) continue;
        final isDark = dark || hl.isDark;
        _fill.color = nvColor(nvResolveHighlightColor(hl.kind, hl.color, dark: isDark));
        final rects = <NvHighlightRect>[];
        for (final b in boxes) {
          final h = (b.bottom - b.top).clamp(1.0, double.infinity);
          final rawW = b.right - b.left;
          final w = rawW > 0.0 ? rawW : (h * 0.25).clamp(1.0, double.infinity);
          _canvas.drawRect(Rect.fromLTWH(rect.left + b.left, rect.top + b.top, w, h), _fill);
          rects.add((x: b.left, y: b.top, width: w, height: h));
        }
        // Derive start/end handles from explicit logical endpoint carets for bidi accuracy.
        final startCaret = painter.getOffsetForCaret(
          TextPosition(offset: u16s, affinity: TextAffinity.downstream),
          Rect.zero,
        );
        final endCaret = painter.getOffsetForCaret(
          TextPosition(offset: u16e, affinity: TextAffinity.upstream),
          Rect.zero,
        );
        final first = rects.first;
        final last = rects.last;
        final computed = nvComputeSelectionHandlesAt(
          startX: startCaret.dx,
          startTop: first.y,
          startBottom: first.y + first.height,
          startRtl: boxes.first.direction == TextDirection.rtl,
          endX: endCaret.dx,
          endTop: last.y,
          endBottom: last.y + last.height,
          endRtl: boxes.last.direction == TextDirection.rtl,
          showStart: hl.showStartHandle,
          showEnd: hl.showEndHandle,
        );
        final hCol = nvSelectionHandleColor(dark: isDark);
        if (computed.start case final sh?) handles.add((sh, hCol));
        if (computed.end case final eh?) handles.add((eh, hCol));
      }
    }
    return handles;
  }

  void _paintSelectionHandles(Rect rect, List<(NvSelectionHandleGeom, int)> handles) {
    if (handles.isEmpty) return;
    for (final (h, col) in handles) {
      _fill.color = nvColor(col);
      final x = rect.left + h.x;
      final top = rect.top + h.topY;
      final height = (h.bottomY - h.topY).clamp(1.0, double.infinity);
      _canvas.drawRect(Rect.fromLTWH(x - h.stemWidth * 0.5, top, h.stemWidth, height), _fill);
      _canvas.drawCircle(Offset(rect.left + h.knobCx, rect.top + h.knobCy), h.knobRadius, _fill);
    }
  }

  void _paintParagraphLayers(
    List<NvRunKey> runKeys,
    String fullText,
    TextAlign align,
    TextDirection dir,
    int? maxLines,
    int whiteSpace,
    Rect rect,
    List<NvTextHighlightSpan> spans,
    bool dark,
  ) {
    var handles = const <(NvSelectionHandleGeom, int)>[];
    for (var layer = -1; layer < runKeys.length; layer++) {
      if (layer >= 0 && runKeys[layer].baselineShift == 0) continue;
      final key = NvParagraphKey(runKeys, align, dir, maxLines, rect.width,
          whiteSpace: whiteSpace, layer: layer < 0 ? null : layer);
      _usedParagraphs.add(key);
      final painter = _paragraphs[key] ??= nvParagraphPainter(runKeys,
          align: align, textDirection: dir, maxLines: maxLines, layer: key.layer);
      final dy = layer < 0 ? 0.0 : -runKeys[layer].baselineShift;
      final laid = nvLayoutInBox(painter, rect.width, _ctx.devicePixelRatio, whiteSpace: whiteSpace);
      if (layer < 0 && spans.isNotEmpty) {
        handles = _paintHighlightRects(laid, rect, fullText, spans, dark: dark);
      }
      final origin = rect.topLeft.translate(0, dy);
      void lines({required bool behind}) => nvPaintRunLines(_canvas, laid, runKeys, origin,
          devicePixelRatio: _ctx.devicePixelRatio, behind: behind, layer: key.layer);
      lines(behind: true);
      laid.paint(_canvas, origin);
      lines(behind: false);
    }
    _paintSelectionHandles(rect, handles);
  }
}
