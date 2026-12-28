/// Typography resolution and color conversion over a published runtime scene: one inherited
/// [NvTextStyle] per node, following the host rule (`nv::host::inherit_text_style`): a
/// `Typography` field applies exactly when its `__explicit` override bit is on; otherwise the
/// parent's value flows down, whatever the row's default bits hold.
library;

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform;
import 'package:flutter/painting.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_tree.dart' show NvSceneResources;

/// Cache version of [resourceId] in [resources], or `0` when unset/unavailable.
int nvResourceVersion(int resourceId, NvSceneResources? resources) =>
    resourceId != 0 && resources != null ? resources.versions.versionOf(resourceId) : 0;

/// Decodes an `nv.res.text` resource [resourceId] via [tryDecodeTextRes], returning `null` when
/// unset, unavailable, empty, or malformed.
String? nvResolveTextRes(int resourceId, NvSceneResources? resources) {
  if (resourceId == 0 || resources == null) return null;
  final bytes = resources.payload(resourceId, expectedKind: nvTextResKind);
  if (bytes == null) return null;
  final decoded = tryDecodeTextRes(bytes);
  return decoded == null || decoded.isEmpty ? null : decoded;
}

/// `(tag, value)` settings of the `nv.res.font_variations` (or, with [features],
/// `nv.res.font_features`) resource [resourceId]; empty when unset, unavailable or malformed.
List<(int, double)> nvDecodeFontSettings(int resourceId, NvSceneResources? resources, {bool features = false}) {
  if (resourceId == 0 || resources == null) return const [];
  final kind = features ? TypographyTable.fontFeaturesResourceKind : TypographyTable.fontVariationsResourceKind;
  final bytes = resources.payload(resourceId, expectedKind: kind);
  final view = bytes == null ? null : NvFontSettingsView.tryDecode(bytes, features: features);
  if (view == null || view.isEmpty) return const [];
  return List<(int, double)>.generate(view.length, (i) => (view.tagWord(i), view.value(i)), growable: false);
}

/// Resolved families per `(target platform, css)`: generic keywords map per platform, so switching
/// `debugDefaultTargetPlatformOverride` never serves another platform's list.
final Map<(TargetPlatform, String), (String?, List<String>?)> _fontFamilies =
    <(TargetPlatform, String), (String?, List<String>?)>{};

/// Flutter `(fontFamily, fontFamilyFallback)` of the CSS `font-family` list [css]
/// ([nvSplitFontFamilies]): names in authored order, so the first installed one shapes the text.
/// A generic keyword ends the list (it always resolves) and maps to the platform's family
/// (`monospace` is Menlo on Apple, Consolas on Windows, the `monospace` alias elsewhere);
/// `sans-serif` / `system-ui` / `fantasy` mean Flutter's default UI font.
(String?, List<String>?) nvFlutterFontFamilies(String? css) {
  if (css == null || css.isEmpty) return (null, null);
  final platform = defaultTargetPlatform;
  final cacheKey = (platform, css);
  final cached = _fontFamilies[cacheKey];
  if (cached != null) return cached;
  final apple = platform == TargetPlatform.iOS || platform == TargetPlatform.macOS;
  final windows = platform == TargetPlatform.windows;
  final names = <String>[];
  for (final (name, quoted) in nvSplitFontFamilies(css)) {
    final generic = quoted ? NvGenericFontFamily.none : nvGenericFontFamily(name);
    if (generic == NvGenericFontFamily.none) {
      names.add(name);
      continue;
    }
    final mapped = switch (generic) {
      NvGenericFontFamily.monospace => apple ? 'Menlo' : (windows ? 'Consolas' : 'monospace'),
      NvGenericFontFamily.serif => apple || windows ? 'Times New Roman' : 'serif',
      NvGenericFontFamily.cursive => apple ? 'Snell Roundhand' : (windows ? 'Comic Sans MS' : 'cursive'),
      _ => null,
    };
    if (mapped != null) names.add(mapped);
    break;
  }
  final resolved = names.isEmpty ? (null, null) : (names.first, names.length > 1 ? names.sublist(1) : null);
  if (_fontFamilies.length >= 256) _fontFamilies.clear();
  return _fontFamilies[cacheKey] = resolved;
}

/// Opaque black: the default text color of every backend.
const int nvDefaultTextColor = 0xFF000000;

/// Flutter [Color] of a packed `r | g << 8 | b << 16 | a << 24` word.
Color nvColor(int packed) =>
    Color.fromARGB((packed >>> 24) & 0xFF, packed & 0xFF, (packed >>> 8) & 0xFF, (packed >>> 16) & 0xFF);

/// Packs a Flutter [Color] into a little-endian `r | g << 8 | b << 16 | a << 24` word.
int nvPackFlutterColorRgba(Color c) {
  final r = (c.r * 255.0).round().clamp(0, 255);
  final g = (c.g * 255.0).round().clamp(0, 255);
  final b = (c.b * 255.0).round().clamp(0, 255);
  final a = (c.a * 255.0).round().clamp(0, 255);
  return r | (g << 8) | (b << 16) | (a << 24);
}

/// Flutter [FontWeight] nearest to CSS numeric [weight] (clamped to `100..900`).
FontWeight nvFontWeight(int weight) => FontWeight.values[((weight.clamp(100, 900) + 50) ~/ 100) - 1];

/// Current Unix epoch seconds as a [BigInt], using an injected [clock] when present.
BigInt nvCurrentEpochS(int Function()? clock) =>
    BigInt.from(clock != null ? clock() : DateTime.now().millisecondsSinceEpoch ~/ 1000);

/// Inherited `Typography.color` for [index], or [nvDefaultTextColor] when absent.
int nvInheritedTextColor(SceneReader s, TableReader? typo, int index) {
  final row = s.inheritedRowOf(typo, index, TypographyTable.color);
  return row >= 0 ? typo!.color(row, TypographyTable.color).packed : nvDefaultTextColor;
}

/// Inherited text attributes of one node.
final class NvTextStyle {
  const NvTextStyle({
    this.color = nvDefaultTextColor,
    this.fontSize = 16,
    this.fontWeight = 400,
    this.italic = false,
    this.textAlign = NvTextAlign.start,
    this.fontFamily,
    this.letterSpacing,
    this.lineHeight,
    this.maxLines,
    this.decoration = 0,
    this.decorationStyle = NvTextDecorationStyle.solid,
    this.textTransform = NvTextTransform.none,
    this.fontVariations = 0,
    this.fontFeatures = 0,
    this.userSelect = NvUserSelect.auto,
  });

  /// Packed RGBA.
  final int color;
  final double fontSize;
  final int fontWeight;
  final bool italic;

  /// `NvTextAlign` word value.
  final int textAlign;
  final String? fontFamily;
  final double? letterSpacing;

  /// Line height in points (percent lengths resolve against [fontSize]).
  final double? lineHeight;
  final int? maxLines;

  /// `NvTextDecoration` bits.
  final int decoration;

  /// `NvTextDecorationStyle` word value (`solid`, `double`, `dotted`, `dashed`, `wavy`).
  final int decorationStyle;

  /// `NvTextTransform` word value.
  final int textTransform;

  /// `nv.res.font_variations` resource ID (`0` = normal / none).
  final int fontVariations;

  /// `nv.res.font_features` resource ID (`0` = normal / none).
  final int fontFeatures;

  /// `NvUserSelect` word value (`auto`, `none`, `text`, `all`).
  final int userSelect;

  /// Whether this text node explicitly allows user selection.
  bool get isSelectable => userSelect == NvUserSelect.text || userSelect == NvUserSelect.all;

  /// This style overridden by node [index]'s `Typography` row in [table] (if any).
  NvTextStyle resolve(SceneReader s, TableReader? table, int index, {NvSceneResources? resources}) {
    final row = s.rowOf(table, index);
    if (row < 0) {
      return this;
    }
    final t = table!;
    final mask = t.explicitMask(row);
    if (mask == 0) {
      return this;
    }
    bool has(FieldSpec f) => f.isExplicitIn(mask);
    final rawSize = has(TypographyTable.fontSize) ? t.f32(row, TypographyTable.fontSize) : fontSize;
    final size = rawSize.isFinite && rawSize > 0 ? rawSize : fontSize;
    final family = has(TypographyTable.fontFamily)
        ? nvResolveTextRes(t.resource(row, TypographyTable.fontFamily), resources)
        : fontFamily;
    return NvTextStyle(
      color: has(TypographyTable.color) ? t.color(row, TypographyTable.color).packed : color,
      fontSize: size,
      fontWeight: has(TypographyTable.fontWeight) ? t.u32(row, TypographyTable.fontWeight) : fontWeight,
      italic: has(TypographyTable.fontStyle)
          ? t.enumValue(row, TypographyTable.fontStyle) != NvFontStyle.normal
          : italic,
      textAlign: has(TypographyTable.textAlign) ? t.enumValue(row, TypographyTable.textAlign) : textAlign,
      fontFamily: family == null || family.isEmpty ? null : family,
      letterSpacing: has(TypographyTable.letterSpacing)
          ? _letterSpacing(t.f32(row, TypographyTable.letterSpacing), letterSpacing)
          : letterSpacing,
      // The `LengthValue` is decoded only when the row sets a line height.
      lineHeight: has(TypographyTable.lineHeight)
          ? _lineHeight(t.length(row, TypographyTable.lineHeight), size, lineHeight)
          : lineHeight,
      maxLines: has(TypographyTable.maxLines) ? t.optU32(row, TypographyTable.maxLines) : maxLines,
      decoration: has(TypographyTable.textDecoration) ? t.u32(row, TypographyTable.textDecoration) : decoration,
      decorationStyle: has(TypographyTable.textDecorationStyle)
          ? t.enumValue(row, TypographyTable.textDecorationStyle)
          : decorationStyle,
      textTransform: has(TypographyTable.textTransform) ? t.enumValue(row, TypographyTable.textTransform) : textTransform,
      fontVariations: has(TypographyTable.fontVariations) ? t.resource(row, TypographyTable.fontVariations) : fontVariations,
      fontFeatures: has(TypographyTable.fontFeatures) ? t.resource(row, TypographyTable.fontFeatures) : fontFeatures,
      userSelect: has(TypographyTable.userSelect) ? t.enumValue(row, TypographyTable.userSelect) : userSelect,
    );
  }

  /// Applies [textTransform] to [text] when rendering outside compiled `ParagraphSlabs`.
  String applyTextTransform(String text) {
    if (text.isEmpty || textTransform == NvTextTransform.none) return text;
    if (textTransform == NvTextTransform.uppercase) return text.toUpperCase();
    if (textTransform == NvTextTransform.lowercase) return text.toLowerCase();
    if (textTransform == NvTextTransform.capitalize) {
      final buf = StringBuffer();
      var atWordStart = true;
      for (final r in text.runes) {
        final ch = String.fromCharCode(r);
        final isAlphaNum = RegExp(r'[\p{L}\p{N}]', unicode: true).hasMatch(ch);
        if (isAlphaNum) {
          buf.write(atWordStart ? ch.toUpperCase() : ch);
          atWordStart = false;
        } else {
          buf.write(ch);
          if (r != 0x27 && r != 0x2019) atWordStart = true;
        }
      }
      return buf.toString();
    }
    return text;
  }

  /// Keeps [fallback] (the parent's value) on NaN / infinite wire values, matching Rust
  /// `resolve_inherited_text` and C++ `inherit_text_style`.
  static double? _letterSpacing(double v, double? fallback) => v.isFinite ? v : fallback;

  /// Resolves an explicit line height: `auto` (or valid `0`) resets to normal (`null`), whereas
  /// invalid (NaN / infinite / negative) values inherit [fallback].
  static double? _lineHeight(LengthValue lh, double fontSize, double? fallback) => switch (lh.unit) {
        LengthUnit.points => !lh.value.isFinite || lh.value < 0
            ? fallback
            : lh.value > 0
                ? lh.value
                : null,
        LengthUnit.percent => !lh.value.isFinite || lh.value < 0
            ? fallback
            : lh.value > 0
                ? fontSize * lh.value / 100
                : null,
        _ => null,
      };

  /// Cache version of this style's font settings resources in [resources].
  int fontSettingsVersion(NvSceneResources? resources) =>
      Object.hash(nvResourceVersion(fontVariations, resources), nvResourceVersion(fontFeatures, resources));

  /// Flutter text style (optionally with [colorOverride] and [resources] for OpenType settings).
  TextStyle toTextStyle({int? colorOverride, NvSceneResources? resources}) {
    final (family, fallback) = nvFlutterFontFamilies(fontFamily);
    return TextStyle(
      color: nvColor(colorOverride ?? color),
      fontSize: fontSize,
      fontWeight: nvFontWeight(fontWeight),
      fontStyle: italic ? FontStyle.italic : FontStyle.normal,
      fontFamily: family,
      fontFamilyFallback: fallback,
      fontVariations: switch (nvDecodeFontSettings(fontVariations, resources)) {
        final axes when axes.isNotEmpty => [for (final (t, v) in axes) FontVariation(_tag(t), v)],
        _ => null,
      },
      fontFeatures: switch (nvDecodeFontSettings(fontFeatures, resources, features: true)) {
        final feats when feats.isNotEmpty => [for (final (t, v) in feats) FontFeature(_tag(t), v.toInt())],
        _ => null,
      },
      letterSpacing: letterSpacing,
      height: lineHeight != null && fontSize > 0 ? lineHeight! / fontSize : null,
      decoration: TextDecoration.combine([
        if (decoration & NvTextDecoration.underline != 0) TextDecoration.underline,
        if (decoration & NvTextDecoration.overline != 0) TextDecoration.overline,
        if (decoration & NvTextDecoration.lineThrough != 0) TextDecoration.lineThrough,
      ]),
      decorationStyle: decoration != 0 ? nvTextDecorationStyle(decorationStyle) : null,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is NvTextStyle &&
      other.color == color &&
      other.fontSize == fontSize &&
      other.fontWeight == fontWeight &&
      other.italic == italic &&
      other.textAlign == textAlign &&
      other.fontFamily == fontFamily &&
      other.letterSpacing == letterSpacing &&
      other.lineHeight == lineHeight &&
      other.maxLines == maxLines &&
      other.decoration == decoration &&
      other.decorationStyle == decorationStyle &&
      other.fontVariations == fontVariations &&
      other.fontFeatures == fontFeatures;

  @override
  int get hashCode => Object.hash(color, fontSize, fontWeight, italic, textAlign, fontFamily, letterSpacing,
      lineHeight, maxLines, decoration, decorationStyle, fontVariations, fontFeatures);

  static String _tag(int w) =>
      String.fromCharCodes(<int>[(w >>> 24) & 0xFF, (w >>> 16) & 0xFF, (w >>> 8) & 0xFF, w & 0xFF]);

  TextAlign get flutterAlign => nvTextAlign(textAlign);
}

/// Maps `NvTextDecorationStyle` wire values to Flutter's native [TextDecorationStyle].
TextDecorationStyle nvTextDecorationStyle(int v) => switch (v) {
      NvTextDecorationStyle.double => TextDecorationStyle.double,
      NvTextDecorationStyle.dotted => TextDecorationStyle.dotted,
      NvTextDecorationStyle.dashed => TextDecorationStyle.dashed,
      NvTextDecorationStyle.wavy => TextDecorationStyle.wavy,
      _ => TextDecorationStyle.solid,
    };

/// Maps an `NvTextAlign` wire word to Flutter [TextAlign].
TextAlign nvTextAlign(int textAlign) => switch (textAlign) {
      NvTextAlign.end => TextAlign.end,
      NvTextAlign.left => TextAlign.left,
      NvTextAlign.right => TextAlign.right,
      NvTextAlign.center => TextAlign.center,
      NvTextAlign.justify => TextAlign.justify,
      _ => TextAlign.start,
    };
