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
  final Map<NvParagraphKey, _Shaped> _cache = <NvParagraphKey, _Shaped>{};

  /// Content-box size of [paragraph] wrapped within [maxWidth] (`infinity` = one line per hard
  /// break): the longest laid-out line and the total height.
  NvLeafMeasureSize? measure(NvMeasuredParagraph paragraph, double maxWidth) {
    final shaped = _shape(paragraph);
    if (shaped == null) return null;
    final p = shaped.painter..layout(maxWidth: maxWidth.isFinite ? maxWidth : double.infinity);
    return NvLeafMeasureSize(p.width, p.height);
  }

  /// Measures [paragraph] at [maxWidth] and extracts exact paragraph-content-local boxes for every
  /// `WidgetSpan` / `Display::InlineBlock` placeholder directly from [TextPainter.inlinePlaceholderBoxes]
  /// so laid-out widget positions match Flutter's painted `U+FFFC` holes across wrapped lines and RTL.
  (NvLeafMeasureSize, List<NvPlaceholderBox>)? layoutPlaceholders(
    NvMeasuredParagraph paragraph,
    double maxWidth,
  ) {
    final shaped = _shape(paragraph);
    if (shaped == null) return null;
    final limit = maxWidth.isFinite ? maxWidth : double.infinity;
    // Pass `minWidth: limit` so centered/right/RTL placeholder coordinates match `nvLayoutInBox`
    // painting, while returning tight longest-line `outWidth` matching `TextWidthBasis.longestLine`.
    final p = shaped.painter..layout(minWidth: limit.isFinite ? limit : 0.0, maxWidth: limit);
    var tightWidth = 0.0;
    for (final line in p.computeLineMetrics()) {
      if (line.width > tightWidth) tightWidth = line.width;
    }
    final outWidth = tightWidth > 0.0 ? tightWidth : p.width;
    final rawBoxes = p.inlinePlaceholderBoxes;
    final out = <NvPlaceholderBox>[];
    if (rawBoxes != null && rawBoxes.isNotEmpty) {
      final n = rawBoxes.length < shaped.placeholderNodeIds.length ? rawBoxes.length : shaped.placeholderNodeIds.length;
      for (var i = 0; i < n; i++) {
        final b = rawBoxes[i];
        out.add(NvPlaceholderBox(
          nodeId: shaped.placeholderNodeIds[i],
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
    final shaped = _shape(paragraph);
    if (shaped == null) return 0;
    final p = nvLayoutInBox(shaped.painter, boxWidth, devicePixelRatio(), whiteSpace: paragraph.whiteSpace);
    if (y < 0 || y > p.height) return 0;
    final point = Offset(x, y);
    for (var i = 0; i < shaped.nodeIds.length; i++) {
      if (shaped.hidden[i] || shaped.ends[i] == shaped.starts[i]) continue;
      for (final box in p.getBoxesForSelection(TextSelection(baseOffset: shaped.starts[i], extentOffset: shaped.ends[i]))) {
        if (box.toRect().contains(point)) return shaped.nodeIds[i];
      }
    }
    return 0;
  }

  /// Number of cached paragraph painters.
  int get cachedParagraphs => _cache.length;

  /// Drops every cached painter (memory pressure, disposal).
  void trim() {
    for (final s in _cache.values) {
      s.painter.dispose();
    }
    _cache.clear();
  }

  _Shaped? _shape(NvMeasuredParagraph paragraph) {
    final keys = <NvRunKey>[];
    final nodeIds = <int>[];
    final hidden = <bool>[];
    final placeholderNodeIds = <int>[];
    for (final run in paragraph.runs) {
      final isPh = (run.runFlags & textRunFlagPlaceholder) != 0;
      final text = isPh ? '\uFFFC' : paragraph.runText(run);
      if (text.isEmpty) continue;
      keys.add(nvRunKey(text, run, paragraph.runFontFamily(run),
          fallbackSize: isPh ? 16.0 : 0,
          fallbackFamily: defaultFontFamily,
          variations: paragraph.runVariations(run),
          features: paragraph.runFeatures(run)));
      nodeIds.add(run.nodeId);
      hidden.add((run.runFlags & textRunFlagHidden) != 0);
      if (isPh) placeholderNodeIds.add(run.nodeId);
    }
    // Placeholder runs encode outer widget width in `fontSize` (legally 0.0 for empty InlineBlock);
    // only non-placeholder text runs require positive `size`.
    if (keys.isEmpty || keys.any((k) => !k.placeholder && !(k.size > 0))) return null;
    final align = nvTextAlign(paragraph.textAlign);
    final dir = paragraph.baseDirection == baseDirRtl ? TextDirection.rtl : TextDirection.ltr;
    final maxLines = paragraph.maxLines == 0 ? null : paragraph.maxLines;
    final key = NvParagraphKey(keys, align, dir, maxLines, 0);
    final hit = _cache.remove(key);
    if (hit != null) return _cache[key] = hit;
    if (_cache.length >= _maxCached) {
      final oldest = _cache.keys.first;
      _cache.remove(oldest)!.painter.dispose();
    }
    final starts = <int>[], ends = <int>[];
    var at = 0;
    for (final k in keys) {
      starts.add(at);
      at += k.text.length;
      ends.add(at);
    }
    return _cache[key] = _Shaped(
      nvParagraphPainter(keys,
          align: align, textDirection: dir, maxLines: maxLines, widthBasis: TextWidthBasis.longestLine),
      nodeIds,
      hidden,
      starts,
      ends,
      placeholderNodeIds,
    );
  }
}

/// A cached painter with each visible run's owning node and UTF-16 range.
final class _Shaped {
  _Shaped(this.painter, this.nodeIds, this.hidden, this.starts, this.ends, this.placeholderNodeIds);
  final TextPainter painter;
  final List<int> nodeIds;
  final List<bool> hidden;
  final List<int> starts;
  final List<int> ends;
  final List<int> placeholderNodeIds;
}
