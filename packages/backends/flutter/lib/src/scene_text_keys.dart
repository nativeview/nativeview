/// Internal text/paragraph layout cache keys for [NvScenePainter].
library;

import 'package:flutter/painting.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_style.dart';
import 'scene_tree.dart' show NvSceneResources;

typedef NvRunKey = (String, int, int, double, int, bool, String?, double, double, int, int, bool, int, int);

typedef NvTextKey = (String, NvTextStyle, double, int?, int?, int);

extension NvRunKeySpan on NvRunKey {
  TextSpan toSpan(NvSceneResources? resources) {
    final (text, color, bg, size, weight, italic, family, letter, lh, lhUnit, dec, hidden, fvResId, _) = this;
    final lhPts = switch (lhUnit) {
      lineHeightPoints when lh > 0 => lh,
      lineHeightPercent when lh > 0 => size * lh / 100.0,
      _ => null,
    };
    return TextSpan(
      text: text,
      style: TextStyle(
        color: hidden ? const Color(0x00000000) : nvColor(color),
        backgroundColor: !hidden && (bg >>> 24) != 0 ? nvColor(bg) : null,
        fontSize: size,
        fontWeight: FontWeight.values[((weight.clamp(100, 900) + 50) ~/ 100) - 1],
        fontStyle: italic ? FontStyle.italic : FontStyle.normal,
        fontFamily: family,
        fontVariations: nvDecodeFontVariations(fvResId, resources),
        letterSpacing: letter != 0.0 ? letter : null,
        height: lhPts != null && size > 0 ? lhPts / size : null,
        decoration: TextDecoration.combine([
          if (dec & NvTextDecoration.underline != 0) TextDecoration.underline,
          if (dec & NvTextDecoration.overline != 0) TextDecoration.overline,
          if (dec & NvTextDecoration.lineThrough != 0) TextDecoration.lineThrough,
        ]),
      ),
    );
  }
}

final class NvParagraphKey {
  NvParagraphKey(
    this.runs,
    this.align,
    this.textDirection,
    this.maxLines,
    this.width,
    this.fontVariationsResId,
    this.fontVariationsVersion,
  );
  final List<NvRunKey> runs;
  final TextAlign align;
  final TextDirection textDirection;
  final int? maxLines;
  final double width;
  final int fontVariationsResId;
  final int fontVariationsVersion;

  @override
  bool operator ==(Object other) {
    if (other is! NvParagraphKey || other.align != align || other.textDirection != textDirection ||
        other.maxLines != maxLines || other.width != width ||
        other.fontVariationsResId != fontVariationsResId || other.fontVariationsVersion != fontVariationsVersion ||
        other.runs.length != runs.length) {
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
  int get hashCode => Object.hash(
      Object.hashAll(runs), align, textDirection, maxLines, width, fontVariationsResId, fontVariationsVersion);
}
