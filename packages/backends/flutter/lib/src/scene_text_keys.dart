/// Text/paragraph layout keys and the one `TextPainter` construction shared by
/// [NvScenePainter] (paint) and the runtime paragraph measurer (layout), so a line the runtime laid
/// out as fitting paints on one line.
library;

import 'package:flutter/painting.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_style.dart';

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

/// `(tag, value)` OpenType settings (variation axes or features) of one run.
typedef NvFontSettingList = List<(int, double)>;

/// One styled run as the text layout sees it: equal keys shape and paint identically.
final class NvRunKey {
  const NvRunKey(
    this.text, {
    required this.color,
    required this.size,
    this.background = 0,
    this.weight = 400,
    this.italic = false,
    this.family,
    this.letterSpacing = 0,
    this.lineHeight = 0,
    this.lineHeightUnit = 0,
    this.decoration = 0,
    this.decorationStyle = NvTextDecorationStyle.solid,
    this.hidden = false,
    this.variations = const [],
    this.features = const [],
    this.baselineShift = 0,
  });

  final String text;
  final int color;
  final int background;
  final double size;
  final int weight;
  final bool italic;
  final String? family;
  final double letterSpacing;
  final double lineHeight;
  final int lineHeightUnit;
  final int decoration;
  final int decorationStyle;
  final bool hidden;
  final NvFontSettingList variations;
  final NvFontSettingList features;

  /// Core-resolved superscript / subscript baseline shift in logical points (positive raises);
  /// paint-only, the line keeps its unshifted metrics.
  final double baselineShift;

  /// This run as a [TextSpan]; with [visible] `false` it keeps its shape but paints nothing.
  TextSpan toSpan({bool visible = true}) {
    final lhPts = switch (lineHeightUnit) {
      lineHeightPoints when lineHeight > 0 => lineHeight,
      lineHeightPercent when lineHeight > 0 => size * lineHeight / 100.0,
      _ => null,
    };
    final shows = visible && !hidden;
    final (fontFamily, fontFamilyFallback) = nvFlutterFontFamilies(family);
    return TextSpan(
      text: text,
      style: TextStyle(
        color: shows ? nvColor(color) : const Color(0x00000000),
        backgroundColor: shows && (background >>> 24) != 0 ? nvColor(background) : null,
        fontSize: size,
        fontWeight: nvFontWeight(weight),
        fontStyle: italic ? FontStyle.italic : FontStyle.normal,
        fontFamily: fontFamily,
        fontFamilyFallback: fontFamilyFallback,
        fontVariations: variations.isEmpty ? null : [for (final (t, v) in variations) FontVariation(nvTagString(t), v)],
        fontFeatures: features.isEmpty ? null : [for (final (t, v) in features) FontFeature(nvTagString(t), v.toInt())],
        letterSpacing: letterSpacing != 0.0 ? letterSpacing : null,
        height: lhPts != null && size > 0 ? lhPts / size : null,
        decoration: TextDecoration.combine([
          if (decoration & NvTextDecoration.underline != 0) TextDecoration.underline,
          if (decoration & NvTextDecoration.overline != 0) TextDecoration.overline,
          if (decoration & NvTextDecoration.lineThrough != 0) TextDecoration.lineThrough,
        ]),
        decorationStyle: decoration != 0 ? nvTextDecorationStyle(decorationStyle) : null,
      ),
    );
  }

  @override
  bool operator ==(Object other) =>
      other is NvRunKey &&
      other.text == text &&
      other.color == color &&
      other.background == background &&
      other.size == size &&
      other.weight == weight &&
      other.italic == italic &&
      other.family == family &&
      other.letterSpacing == letterSpacing &&
      other.lineHeight == lineHeight &&
      other.lineHeightUnit == lineHeightUnit &&
      other.decoration == decoration &&
      other.decorationStyle == decorationStyle &&
      other.hidden == hidden &&
      other.baselineShift == baselineShift &&
      _sameSettings(other.variations, variations) &&
      _sameSettings(other.features, features);

  @override
  int get hashCode => Object.hash(text, color, background, size, weight, italic, family, letterSpacing, lineHeight,
      lineHeightUnit, decoration, decorationStyle, hidden, baselineShift, Object.hashAll(variations), Object.hashAll(features));
}

bool _sameSettings(NvFontSettingList a, NvFontSettingList b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

/// Four-character ASCII string of a big-endian OpenType tag word.
String nvTagString(int w) =>
    String.fromCharCodes(<int>[(w >>> 24) & 0xFF, (w >>> 16) & 0xFF, (w >>> 8) & 0xFF, w & 0xFF]);

/// Run key of [run] showing [text] in [family] (empty: [fallbackFamily]) with its decoded
/// [variations] / [features]; an unset font size falls back to [fallbackSize].
NvRunKey nvRunKey(String text, TextRun run, String family,
        {required double fallbackSize,
        required String? fallbackFamily,
        NvFontSettingList variations = const [],
        NvFontSettingList features = const []}) =>
    NvRunKey(
      text,
      color: run.color,
      background: run.background,
      size: run.fontSize.isFinite && run.fontSize > 0 ? run.fontSize : fallbackSize,
      weight: run.fontWeight,
      italic: run.fontStyle != NvFontStyle.normal,
      family: family.isEmpty ? fallbackFamily : family,
      letterSpacing: run.letterSpacing.isFinite ? run.letterSpacing : 0.0,
      lineHeight: run.lineHeight.isFinite ? run.lineHeight : 0.0,
      lineHeightUnit: run.lineHeightUnit,
      decoration: run.textDecoration,
      decorationStyle: run.textDecorationStyle,
      hidden: (run.runFlags & textRunFlagHidden) != 0,
      variations: variations,
      features: features,
      baselineShift: run.baselineShift.isFinite ? run.baselineShift : 0.0,
    );

/// Unlaid-out painter of [runs], wrapping with [align] / [textDirection] and ellipsizing after
/// [maxLines] (`null` / `0` = unlimited). With [layer] `null` every unshifted run paints and
/// shifted ones only keep their place; with [layer] `i` only run `i` paints (the caller offsets it
/// by its baseline shift).
TextPainter nvParagraphPainter(
  List<NvRunKey> runs, {
  required TextAlign align,
  required TextDirection textDirection,
  required int? maxLines,
  TextWidthBasis widthBasis = TextWidthBasis.parent,
  int? layer,
}) =>
    TextPainter(
      text: TextSpan(children: [
        for (var i = 0; i < runs.length; i++)
          runs[i].toSpan(visible: layer == null ? runs[i].baselineShift == 0 : i == layer),
      ]),
      textAlign: align,
      textDirection: textDirection,
      maxLines: maxLines == null || maxLines == 0 ? null : maxLines,
      ellipsis: maxLines == null || maxLines == 0 ? null : '…',
      textWidthBasis: widthBasis,
    );

/// `(text, style, box width, max lines, white-space, font settings versions)`.
typedef NvTextKey = (String, NvTextStyle, double, int?, int, int);

final class NvParagraphKey {
  NvParagraphKey(
    this.runs,
    this.align,
    this.textDirection,
    this.maxLines,
    this.width, {
    this.whiteSpace = NvWhiteSpace.normal,
    this.layer,
  });
  final List<NvRunKey> runs;
  final TextAlign align;
  final TextDirection textDirection;
  final int? maxLines;
  final double width;

  /// [nvParagraphPainter] layer (`null` = the unshifted runs).
  final int? layer;

  /// Paragraph `white-space` (`nowrap` / `pre` never wrap at [width]).
  final int whiteSpace;

  @override
  bool operator ==(Object other) {
    if (other is! NvParagraphKey || other.align != align || other.textDirection != textDirection ||
        other.maxLines != maxLines || other.width != width || other.whiteSpace != whiteSpace ||
        other.layer != layer ||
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
      Object.hashAll(runs), align, textDirection, maxLines, width, layer, whiteSpace);
}
