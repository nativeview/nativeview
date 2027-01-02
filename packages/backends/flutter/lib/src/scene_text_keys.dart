/// Text/paragraph layout keys and the one `TextPainter` construction shared by
/// [NvScenePainter] (paint) and the runtime paragraph measurer (layout), so a line the runtime laid
/// out as fitting paints on one line.
library;

import 'dart:ui' as ui show ParagraphBuilder, PlaceholderAlignment;

import 'package:flutter/painting.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_style.dart';

/// Zero-widget inline placeholder span for [TextPainter] (`Display::InlineBlock` / `WidgetSpan`).
final class _NvPlaceholderSpan extends PlaceholderSpan {
  const _NvPlaceholderSpan({required super.alignment}) : super(baseline: TextBaseline.alphabetic);

  @override
  void build(
    ui.ParagraphBuilder builder, {
    TextScaler textScaler = TextScaler.noScaling,
    List<PlaceholderDimensions>? dimensions,
  }) {
    if (dimensions == null || builder.placeholderCount >= dimensions.length) return;
    final d = dimensions[builder.placeholderCount];
    builder.addPlaceholder(
      d.size.width,
      d.size.height,
      alignment,
      baseline: d.baseline,
      baselineOffset: d.baselineOffset,
    );
  }

  @override
  bool debugAssertIsValid() => true;

  @override
  bool visitChildren(InlineSpanVisitor visitor) => visitor(this);

  @override
  bool visitDirectChildren(InlineSpanVisitor visitor) => true;

  @override
  InlineSpan? getSpanForPositionVisitor(TextPosition position, Accumulator offset) {
    if (position.offset == offset.value) return this;
    offset.increment(1);
    return null;
  }

  @override
  int? codeUnitAtVisitor(int index, Accumulator offset) {
    final local = index - offset.value;
    offset.increment(1);
    return local == 0 ? PlaceholderSpan.placeholderCodeUnit : null;
  }

  @override
  RenderComparison compareTo(InlineSpan other) =>
      identical(this, other) || (other is _NvPlaceholderSpan && other.alignment == alignment && other.baseline == baseline)
          ? RenderComparison.identical
          : RenderComparison.layout;

  @override
  void computeToPlainText(StringBuffer buffer, {bool includeSemanticsLabels = true, bool includePlaceholders = true}) {
    if (includePlaceholders) buffer.write('\uFFFC');
  }

  @override
  void computeSemanticsInformation(List<InlineSpanSemanticsInformation> collector) {}
}

ui.PlaceholderAlignment _placeholderAlignment(int verticalAlign) => switch (verticalAlign) {
      1 || 5 || 6 => ui.PlaceholderAlignment.top,
      2 => ui.PlaceholderAlignment.middle,
      3 || 4 || 7 => ui.PlaceholderAlignment.bottom,
      _ => ui.PlaceholderAlignment.aboveBaseline,
    };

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
    this.decorationColor,
    this.decorationThickness,
    this.underlineOffset,
    this.hidden = false,
    this.variations = const [],
    this.features = const [],
    this.baselineShift = 0,
    this.placeholder = false,
    this.placeholderWidth = 0,
    this.placeholderHeight = 0,
    this.placeholderAlign = 0,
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

  /// Packed color of the lines (`null` = [color]).
  final int? decorationColor;

  /// Thickness of the lines in logical points (`null` = that of the font).
  final double? decorationThickness;

  /// Distance from the baseline down to the upper edge of the underline (`null` = that of the font).
  final double? underlineOffset;

  /// Bits of [decoration] that `nvPaintRunLines` draws itself: a thickness of its own claims all
  /// lines, while an underline offset claims only [NvTextDecoration.underline] so overline and
  /// line-through keep using Flutter's native decoration path untouched.
  int get customLines {
    if (decoration == 0) return 0;
    if (decorationThickness != null) return decoration;
    if (underlineOffset != null) return decoration & NvTextDecoration.underline;
    return 0;
  }

  /// [TextStyle] takes a multiple of the font's thickness and no offset, so `nvPaintRunLines` draws
  /// lines that have a length of their own.
  bool get ownLines => customLines != 0;

  /// True when `nvPaintRunLines` must paint this run's inline background before its behind-glyph
  /// lines so CSS z-order (background -> underline/overline -> glyphs -> line-through) holds.
  bool get ownsBackground => (background >>> 24) != 0 && (customLines & ~NvTextDecoration.lineThrough) != 0;
  final bool hidden;
  final NvFontSettingList variations;
  final NvFontSettingList features;

  /// Core-resolved superscript / subscript baseline shift in logical points (positive raises);
  /// paint-only, the line keeps its unshifted metrics.
  final double baselineShift;
  final bool placeholder;
  final double placeholderWidth;
  final double placeholderHeight;
  final int placeholderAlign;

  /// This run as an [InlineSpan]; with [visible] `false` it keeps its shape but paints nothing.
  InlineSpan toSpan({bool visible = true}) {
    if (placeholder) {
      return _NvPlaceholderSpan(alignment: _placeholderAlignment(placeholderAlign));
    }
    final lhPts = switch (lineHeightUnit) {
      lineHeightPoints when lineHeight > 0 => lineHeight,
      lineHeightPercent when lineHeight > 0 => size * lineHeight / 100.0,
      _ => null,
    };
    final shows = visible && !hidden;
    final nativeDeco = shows ? (decoration & ~customLines) : 0;
    final (fontFamily, fontFamilyFallback) = nvFlutterFontFamilies(family);
    return TextSpan(
      text: text,
      style: TextStyle(
        color: shows ? nvColor(color) : const Color(0x00000000),
        backgroundColor: shows && (background >>> 24) != 0 && !ownsBackground ? nvColor(background) : null,
        fontSize: size,
        fontWeight: nvFontWeight(weight),
        fontStyle: italic ? FontStyle.italic : FontStyle.normal,
        fontFamily: fontFamily,
        fontFamilyFallback: fontFamilyFallback,
        fontVariations: variations.isEmpty ? null : [for (final (t, v) in variations) FontVariation(nvTagString(t), v)],
        fontFeatures: features.isEmpty ? null : [for (final (t, v) in features) FontFeature(nvTagString(t), v.toInt())],
        letterSpacing: letterSpacing != 0.0 ? letterSpacing : null,
        height: lhPts != null && size > 0 ? lhPts / size : null,
        decoration: nativeDeco == 0
            ? TextDecoration.none
            : TextDecoration.combine([
                if (nativeDeco & NvTextDecoration.underline != 0) TextDecoration.underline,
                if (nativeDeco & NvTextDecoration.overline != 0) TextDecoration.overline,
                if (nativeDeco & NvTextDecoration.lineThrough != 0) TextDecoration.lineThrough,
              ]),
        decorationColor: !shows
            ? const Color(0x00000000)
            : decorationColor == null
                ? null
                : nvColor(decorationColor!),
        decorationStyle: nativeDeco == 0 ? null : nvTextDecorationStyle(decorationStyle),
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
      other.decorationColor == decorationColor &&
      other.decorationThickness == decorationThickness &&
      other.underlineOffset == underlineOffset &&
      other.hidden == hidden &&
      other.baselineShift == baselineShift &&
      other.placeholder == placeholder &&
      other.placeholderWidth == placeholderWidth &&
      other.placeholderHeight == placeholderHeight &&
      other.placeholderAlign == placeholderAlign &&
      _sameSettings(other.variations, variations) &&
      _sameSettings(other.features, features);

  @override
  int get hashCode => Object.hash(text, color, background, size, weight, italic, family, letterSpacing, lineHeight,
      lineHeightUnit, decoration, decorationStyle, hidden, baselineShift, placeholder, placeholderWidth,
      placeholderHeight, placeholderAlign, decorationColor,
      Object.hash(decorationThickness, underlineOffset, Object.hashAll(variations), Object.hashAll(features)));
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
    NvFontSettingList features = const []}) {
  final isPh = (run.runFlags & textRunFlagPlaceholder) != 0;
  return NvRunKey(
    isPh ? '\uFFFC' : text,
    color: run.color,
    background: run.background,
    size: !isPh && run.fontSize.isFinite && run.fontSize > 0 ? run.fontSize : (fallbackSize > 0 ? fallbackSize : 16.0),
    weight: run.fontWeight,
    italic: !isPh && run.fontStyle != NvFontStyle.normal,
    family: family.isEmpty ? fallbackFamily : family,
    letterSpacing: !isPh && run.letterSpacing.isFinite ? run.letterSpacing : 0.0,
    lineHeight: !isPh && run.lineHeight.isFinite ? run.lineHeight : 0.0,
    lineHeightUnit: isPh ? 0 : run.lineHeightUnit,
    decoration: isPh ? 0 : run.textDecoration,
    decorationStyle: run.textDecorationStyle,
    decorationColor: run.textDecorationColor,
    decorationThickness: run.textDecorationThickness,
    underlineOffset: run.textUnderlineOffset,
    hidden: (run.runFlags & textRunFlagHidden) != 0,
    variations: isPh ? const [] : variations,
    features: isPh ? const [] : features,
    baselineShift: !isPh && run.baselineShift.isFinite ? run.baselineShift : 0.0,
    placeholder: isPh,
    placeholderWidth: isPh && run.fontSize.isFinite && run.fontSize > 0 ? run.fontSize : 0.0,
    placeholderHeight: isPh && run.lineHeight.isFinite && run.lineHeight > 0 ? run.lineHeight : 0.0,
    placeholderAlign: isPh ? run.lineHeightUnit : 0,
  );
}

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
}) {
  final painter = TextPainter(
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
  List<PlaceholderDimensions>? dims;
  for (final r in runs) {
    if (!r.placeholder) continue;
    (dims ??= <PlaceholderDimensions>[]).add(PlaceholderDimensions(
      size: Size(r.placeholderWidth, r.placeholderHeight),
      alignment: _placeholderAlignment(r.placeholderAlign),
      baseline: TextBaseline.alphabetic,
    ));
  }
  if (dims != null) painter.setPlaceholderDimensions(dims);
  return painter;
}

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
