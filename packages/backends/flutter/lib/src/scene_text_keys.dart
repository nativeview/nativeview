/// Text/paragraph layout keys and the one `TextPainter` construction shared by
/// [NvScenePainter] (paint) and the runtime paragraph measurer (layout), so a line the runtime laid
/// out as fitting paints on one line.
library;

import 'package:flutter/painting.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_style.dart';

typedef NvRunKey = (String, int, int, double, int, bool, String?, double, double, int, int, bool, int, int);

/// Wrap width of text painted in a box [boxWidth] wide at [devicePixelRatio]: layout rounds box
/// edges to the physical pixel grid, so a text box can be up to one device pixel narrower than the
/// width the runtime measured for its content, and that pixel of slack keeps a line measured as
/// fitting on one line.
double nvWrapWidth(double boxWidth, double devicePixelRatio) {
  final slack = devicePixelRatio.isFinite && devicePixelRatio > 0 ? 1.0 / devicePixelRatio : 1.0;
  return boxWidth.isFinite ? (boxWidth + slack).clamp(0.0, double.infinity) : double.infinity;
}

/// Lays [painter] out in a content box [boxWidth] wide exactly as the paint pass places it: lines
/// wrap at [nvWrapWidth] (never under `white-space: nowrap` / `pre`, [whiteSpace]) and align across
/// the whole box (`minWidth`), so `center` / `right` / `end` lines sit where the box puts them
/// instead of collapsing onto the longest line at the box origin.
TextPainter nvLayoutInBox(TextPainter painter, double boxWidth, double devicePixelRatio,
    {int whiteSpace = NvWhiteSpace.normal}) {
  final wrap = nvWrapWidth(boxWidth, devicePixelRatio);
  final noWrap = whiteSpace == NvWhiteSpace.noWrap || whiteSpace == NvWhiteSpace.pre;
  return painter..layout(minWidth: wrap.isFinite ? wrap : 0, maxWidth: noWrap ? double.infinity : wrap);
}

/// Run key of [run] showing [text] in [family] (empty: [fallbackFamily]); an unset font size falls
/// back to [fallbackSize]. [fvVersion] identifies the run's font-variation axes for caching.
NvRunKey nvRunKey(String text, TextRun run, String family,
        {required double fallbackSize, required String? fallbackFamily, required int fvVersion}) =>
    (
      text, run.color, run.background,
      run.fontSize.isFinite && run.fontSize > 0 ? run.fontSize : fallbackSize,
      run.fontWeight, run.fontStyle != NvFontStyle.normal,
      family.isEmpty ? fallbackFamily : family,
      run.letterSpacing.isFinite ? run.letterSpacing : 0.0,
      run.lineHeight.isFinite ? run.lineHeight : 0.0,
      run.lineHeightUnit, run.textDecoration, (run.runFlags & textRunFlagHidden) != 0,
      run.fontVariations, fvVersion,
    );

/// Unlaid-out painter of [runs] ([variations] holds each run's decoded axes), wrapping with
/// [align] / [textDirection] and ellipsizing after [maxLines] (`null` / `0` = unlimited).
TextPainter nvParagraphPainter(
  List<NvRunKey> runs,
  List<List<FontVariation>?> variations, {
  required TextAlign align,
  required TextDirection textDirection,
  required int? maxLines,
  TextWidthBasis widthBasis = TextWidthBasis.parent,
}) =>
    TextPainter(
      text: TextSpan(children: [for (var i = 0; i < runs.length; i++) runs[i].toSpan(variations[i])]),
      textAlign: align,
      textDirection: textDirection,
      maxLines: maxLines == null || maxLines == 0 ? null : maxLines,
      ellipsis: maxLines == null || maxLines == 0 ? null : '…',
      textWidthBasis: widthBasis,
    );

/// `(text, style, box width, max lines, white-space, font-variations version)`.
typedef NvTextKey = (String, NvTextStyle, double, int?, int, int);

extension NvRunKeySpan on NvRunKey {
  /// This run as a [TextSpan] with its decoded font-variation axes [fontVariations].
  TextSpan toSpan(List<FontVariation>? fontVariations) {
    final (text, color, bg, size, weight, italic, family, letter, lh, lhUnit, dec, hidden, _, _) = this;
    final lhPts = switch (lhUnit) {
      lineHeightPoints when lh > 0 => lh,
      lineHeightPercent when lh > 0 => size * lh / 100.0,
      _ => null,
    };
    final (fontFamily, fontFamilyFallback) = nvFlutterFontFamilies(family);
    return TextSpan(
      text: text,
      style: TextStyle(
        color: hidden ? const Color(0x00000000) : nvColor(color),
        backgroundColor: !hidden && (bg >>> 24) != 0 ? nvColor(bg) : null,
        fontSize: size,
        fontWeight: FontWeight.values[((weight.clamp(100, 900) + 50) ~/ 100) - 1],
        fontStyle: italic ? FontStyle.italic : FontStyle.normal,
        fontFamily: fontFamily,
        fontFamilyFallback: fontFamilyFallback,
        fontVariations: fontVariations,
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
    this.fontVariationsVersion, {
    this.whiteSpace = NvWhiteSpace.normal,
  });
  final List<NvRunKey> runs;
  final TextAlign align;
  final TextDirection textDirection;
  final int? maxLines;
  final double width;
  final int fontVariationsResId;
  final int fontVariationsVersion;

  /// Paragraph `white-space` (`nowrap` / `pre` never wrap at [width]).
  final int whiteSpace;

  @override
  bool operator ==(Object other) {
    if (other is! NvParagraphKey || other.align != align || other.textDirection != textDirection ||
        other.maxLines != maxLines || other.width != width || other.whiteSpace != whiteSpace ||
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
      Object.hashAll(runs), align, textDirection, maxLines, width, fontVariationsResId, fontVariationsVersion, whiteSpace);
}
