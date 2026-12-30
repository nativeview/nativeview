/// Flutter paragraph measurer and per-run glyph hit-tester installed on the runtime
/// (`set_paragraph_measurer`): runtime layout measures every text paragraph with the same
/// [TextPainter] construction [NvScenePainter] paints, so wrapping and line heights match Flutter's
/// own shaping instead of the runtime's built-in heuristic.
library;

import 'package:flutter/painting.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_style.dart' show nvTextAlign;
import 'scene_text_keys.dart';

/// Shapes runtime paragraphs with Flutter [TextPainter]s, caching one painter per distinct run
/// list / alignment / direction / line limit (bounded; cleared on [trim]).
final class NvFlutterParagraphMeasurer {
  NvFlutterParagraphMeasurer({this.defaultFontFamily, required this.devicePixelRatio});

  /// Font family of runs that name none (the host's UI font).
  final String? defaultFontFamily;

  /// Current surface device pixel ratio (hit-testing lays out exactly like painting, [nvLayoutInBox]).
  final double Function() devicePixelRatio;

  static const int _maxCached = 512;
  final _cache = <NvParagraphKey, TextPainter>{};

  /// Content-box size of [paragraph] wrapped within [maxWidth] (`infinity` = one line per hard
  /// break): the longest laid-out line and the total height.
  NvLeafMeasureSize? measure(NvMeasuredParagraph paragraph, double maxWidth) {
    final p = _shape(paragraph);
    if (p == null) return null;
    p.layout(maxWidth: maxWidth.isFinite ? maxWidth : double.infinity);
    return NvLeafMeasureSize(p.width, p.height);
  }

  /// Measures [paragraph] at [maxWidth] and extracts exact paragraph-content-local boxes for every
  /// `WidgetSpan` / `Display::InlineBlock` placeholder directly from [TextPainter.inlinePlaceholderBoxes]
  /// so laid-out widget positions match Flutter's painted `U+FFFC` holes across wrapped lines and RTL.
  (NvLeafMeasureSize, List<NvPlaceholderBox>)? layoutPlaceholders(
    NvMeasuredParagraph paragraph,
    double maxWidth,
  ) {
    final p = _shape(paragraph);
    if (p == null) return null;
    final limit = maxWidth.isFinite ? maxWidth : double.infinity;
    // Pass `minWidth: limit` so centered/right/RTL placeholder coordinates match `nvLayoutInBox`
    // painting, while returning tight longest-line `outWidth` matching `TextWidthBasis.longestLine`.
    p.layout(minWidth: limit.isFinite ? limit : 0.0, maxWidth: limit);
    var tightWidth = 0.0;
    for (final line in p.computeLineMetrics()) {
      if (line.width > tightWidth) tightWidth = line.width;
    }
    final outWidth = tightWidth > 0.0 ? tightWidth : p.width;
    final rawBoxes = p.inlinePlaceholderBoxes;
    final out = <NvPlaceholderBox>[];
    if (rawBoxes != null && rawBoxes.isNotEmpty) {
      var i = 0;
      for (final run in paragraph.runs) {
        if (i == rawBoxes.length) break;
        if (run.runFlags & textRunFlagPlaceholder == 0) continue;
        final b = rawBoxes[i++];
        out.add(NvPlaceholderBox(
          nodeId: run.nodeId,
          x: b.left,
          y: b.top,
          width: (b.right - b.left).clamp(0.0, double.infinity),
          height: (b.bottom - b.top).clamp(0.0, double.infinity),
        ));
      }
    }
    return (NvLeafMeasureSize(outWidth, p.height), out);
  }

  /// Raw `NodeId` of the visible run whose glyph boxes contain paragraph-local ([x], [y]) when
  /// [paragraph] is laid out in a [boxWidth]-wide box the way [NvScenePainter] paints it (aligned
  /// across the box, unwrapped under `nowrap` / `pre`), or `0` (trailing whitespace, padding, hidden run).
  int hitTest(NvMeasuredParagraph paragraph, double boxWidth, double x, double y) {
    final runs = <(int, NvRunKey)>[];
    final p = _shape(paragraph, hits: runs);
    if (p == null) return 0;
    nvLayoutInBox(p, boxWidth, devicePixelRatio(), whiteSpace: paragraph.whiteSpace);
    if (y < 0 || y > p.height) return 0;
    final point = Offset(x, y);
    var end = 0;
    for (final (id, run) in runs) {
      final start = end;
      end += run.text.length;
      if (run.hidden) continue;
      for (final box in p.getBoxesForSelection(TextSelection(baseOffset: start, extentOffset: end))) {
        if (box.toRect().contains(point)) return id;
      }
    }
    return 0;
  }

  /// Number of cached paragraph painters.
  int get cachedParagraphs => _cache.length;

  /// Drops every cached painter (memory pressure, disposal).
  void trim() {
    for (final s in _cache.values) {
      s.dispose();
    }
    _cache.clear();
  }

  // The cache owns only glyph layout. Equal text and styles can belong to different nodes.
  TextPainter? _shape(NvMeasuredParagraph paragraph, {List<(int, NvRunKey)>? hits}) {
    final keys = <NvRunKey>[];
    for (final run in paragraph.runs) {
      final isPh = (run.runFlags & textRunFlagPlaceholder) != 0;
      final text = isPh ? '\uFFFC' : paragraph.runText(run);
      if (text.isEmpty) continue;
      // Placeholder fontSize encodes the box width and can legitimately be zero.
      if (!isPh && (!run.fontSize.isFinite || run.fontSize <= 0)) return null;
      final key = nvRunKey(text, run, paragraph.runFontFamily(run),
          fallbackSize: 0,
          fallbackFamily: defaultFontFamily,
          variations: paragraph.runVariations(run),
          features: paragraph.runFeatures(run));
      keys.add(key);
      hits?.add((run.nodeId, key));
    }
    if (keys.isEmpty) return null;
    final align = nvTextAlign(paragraph.textAlign);
    final dir = paragraph.baseDirection == baseDirRtl ? TextDirection.rtl : TextDirection.ltr;
    final maxLines = paragraph.maxLines == 0 ? null : paragraph.maxLines;
    final key = NvParagraphKey(keys, align, dir, maxLines, 0);
    final hit = _cache.remove(key);
    if (hit != null) return _cache[key] = hit;
    if (_cache.length >= _maxCached) {
      _cache.remove(_cache.keys.first)!.dispose();
    }
    return _cache[key] = nvParagraphPainter(keys,
        align: align, textDirection: dir, maxLines: maxLines, widthBasis: TextWidthBasis.longestLine);
  }
}
