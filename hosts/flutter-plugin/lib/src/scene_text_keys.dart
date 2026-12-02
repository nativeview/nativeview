/// Internal text/paragraph layout cache keys for [NveScenePainter].
library;

import 'package:flutter/painting.dart';
import 'package:nve_host/nve_host.dart';

import 'scene_style.dart';

typedef NveRunKey = (String, int, int, double, int, bool, String?, double, double, int, int, bool);

typedef NveTextKey = (String, NveTextStyle, double, int?, int?);

extension NveRunKeySpan on NveRunKey {
  TextSpan toSpan() {
    final (text, color, bg, size, weight, italic, family, letter, lh, lhUnit, dec, hidden) = this;
    final lhPts = switch (lhUnit) {
      lineHeightPoints when lh > 0 => lh,
      lineHeightPercent when lh > 0 => size * lh / 100.0,
      _ => null,
    };
    return TextSpan(
      text: text,
      style: TextStyle(
        color: hidden ? const Color(0x00000000) : nveColor(color),
        backgroundColor: !hidden && (bg >>> 24) != 0 ? nveColor(bg) : null,
        fontSize: size,
        fontWeight: FontWeight.values[((weight.clamp(100, 900) + 50) ~/ 100) - 1],
        fontStyle: italic ? FontStyle.italic : FontStyle.normal,
        fontFamily: family,
        letterSpacing: letter != 0.0 ? letter : null,
        height: lhPts != null && size > 0 ? lhPts / size : null,
        decoration: TextDecoration.combine([
          if (dec & NveTextDecoration.underline != 0) TextDecoration.underline,
          if (dec & NveTextDecoration.overline != 0) TextDecoration.overline,
          if (dec & NveTextDecoration.lineThrough != 0) TextDecoration.lineThrough,
        ]),
      ),
    );
  }
}

final class NveParagraphKey {
  NveParagraphKey(this.runs, this.align, this.textDirection, this.maxLines, this.width);
  final List<NveRunKey> runs;
  final TextAlign align;
  final TextDirection textDirection;
  final int? maxLines;
  final double width;

  @override
  bool operator ==(Object other) {
    if (other is! NveParagraphKey || other.align != align || other.textDirection != textDirection ||
        other.maxLines != maxLines || other.width != width || other.runs.length != runs.length) {
      return false;
    }
    for (var i = 0; i < runs.length; i++) {
      if (other.runs[i] != runs[i]) {
        return false;
      }
    }
    return true;
  }

  @override
  int get hashCode => Object.hash(Object.hashAll(runs), align, textDirection, maxLines, width);
}
