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
    final variations = <List<FontVariation>?>[];
    final nodeIds = <int>[];
    final hidden = <bool>[];
    for (final run in paragraph.runs) {
      final text = paragraph.runText(run);
      if (text.isEmpty) continue;
      final axes = paragraph.runVariations(run);
      keys.add(nvRunKey(text, run, paragraph.runFontFamily(run),
          fallbackSize: 0, fallbackFamily: defaultFontFamily, fvVersion: Object.hashAll(axes)));
      variations.add(axes.isEmpty ? null : [for (final (tag, value) in axes) FontVariation(_tag(tag), value)]);
      nodeIds.add(run.nodeId);
      hidden.add((run.runFlags & textRunFlagHidden) != 0);
    }
    if (keys.isEmpty || keys.any((k) => !(k.$4 > 0))) return null;
    final align = nvTextAlign(paragraph.textAlign);
    final dir = paragraph.baseDirection == baseDirRtl ? TextDirection.rtl : TextDirection.ltr;
    final maxLines = paragraph.maxLines == 0 ? null : paragraph.maxLines;
    final key = NvParagraphKey(keys, align, dir, maxLines, 0, 0, 0);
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
      at += k.$1.length;
      ends.add(at);
    }
    return _cache[key] = _Shaped(
      nvParagraphPainter(keys, variations,
          align: align, textDirection: dir, maxLines: maxLines, widthBasis: TextWidthBasis.longestLine),
      nodeIds,
      hidden,
      starts,
      ends,
    );
  }

  static String _tag(int w) =>
      String.fromCharCodes(<int>[(w >>> 24) & 0xFF, (w >>> 16) & 0xFF, (w >>> 8) & 0xFF, w & 0xFF]);
}

/// A cached painter with each visible run's owning node and UTF-16 range.
final class _Shaped {
  _Shaped(this.painter, this.nodeIds, this.hidden, this.starts, this.ends);
  final TextPainter painter;
  final List<int> nodeIds;
  final List<bool> hidden;
  final List<int> starts;
  final List<int> ends;
}
