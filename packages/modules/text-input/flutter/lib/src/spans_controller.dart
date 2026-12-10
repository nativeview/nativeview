/// Styled [TextEditingController] and [TextSpan] builder for `nv.res.text_input_spans` in Flutter.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart' show NvSceneResources, ResourceVersions, SceneReader;
import 'package:nativeview_text_input_dart/nativeview_text_input_dart.dart';

/// Bounded LRU cache of decoded [NvTextInputSpans] keyed by `(spansId, version)` via
/// per-[NvSceneResources] [ResourceVersions], avoiding repeated wire decode + XXH64 hashing on
/// unchanged frames while eagerly retiring entries on `dirty_resources`, frame gaps, or epoch resets.
final class NvTextInputSpansCache {
  NvTextInputSpansCache({this.maxEntries = 64})
      : assert(maxEntries > 0, 'maxEntries must be positive');

  final int maxEntries;
  final Map<(int, int), NvTextInputSpans?> _entries = <(int, int), NvTextInputSpans?>{};
  final Expando<ResourceVersions> _versionsByResources =
      Expando<ResourceVersions>('NvTextInputSpansCache.versions');
  int _decodeCount = 0;

  int get decodeCount => _decodeCount;

  int get length => _entries.length;

  ResourceVersions _versionsFor(NvSceneResources resources) =>
      _versionsByResources[resources] ??= ResourceVersions();

  void _evictVersion(int retiredVersion) {
    _entries.removeWhere((key, _) => key.$2 == retiredVersion);
  }

  /// Folds [scene]'s frame id, epoch, and `dirty_resources` into [resources]' version table.
  void observeFrame(SceneReader scene, NvSceneResources? resources) {
    if (resources != null) {
      _versionsFor(resources).observeScene(scene, onRetired: _evictVersion);
    }
  }

  /// Returns cached decoded [NvTextInputSpans] for [spansId], decoding only on version miss.
  NvTextInputSpans? resolve(SceneReader scene, NvSceneResources? resources, int spansId) {
    if (spansId == 0 || resources == null) {
      return null;
    }
    final versions = _versionsFor(resources)..observeScene(scene, onRetired: _evictVersion);
    final key = (spansId, versions.versionOf(spansId));
    if (_entries.containsKey(key)) {
      final hit = _entries.remove(key);
      _entries[key] = hit;
      return hit;
    }
    _decodeCount++;
    final decoded = decodeTextInputSpans(
      resources.payload(spansId, expectedKind: TextInputTable.spansResourceKind),
    );
    if (_entries.length >= maxEntries) {
      _entries.remove(_entries.keys.first);
    }
    _entries[key] = decoded;
    return decoded;
  }

  void clear() {
    _entries.clear();
  }
}

/// Maps a CSS font weight (`1..=1000`) to Flutter's nearest [FontWeight] step, matching
/// `packages/backends/flutter`'s `NvTextStyle` weight quantization.
FontWeight nvSpanFontWeight(int weight) =>
    FontWeight.values[((weight.clamp(100, 900) + 50) ~/ 100) - 1];

/// Converts packed little-endian RGBA `(r, g, b, a)` channels to a Flutter [Color].
Color nvSpanRgbaColor(int rgba) => Color.fromARGB(
      (rgba >>> 24) & 0xFF,
      rgba & 0xFF,
      (rgba >>> 8) & 0xFF,
      (rgba >>> 16) & 0xFF,
    );

TextDecoration? _combineDecorations({
  TextDecoration? base,
  required bool underline,
  required bool lineThrough,
}) {
  final hasBase = base != null && base != TextDecoration.none;
  final wantUnderline = underline || (hasBase && base.contains(TextDecoration.underline));
  final wantStrike = lineThrough || (hasBase && base.contains(TextDecoration.lineThrough));
  final wantOverline = hasBase && base.contains(TextDecoration.overline);
  final parts = <TextDecoration>[
    if (wantUnderline) TextDecoration.underline,
    if (wantStrike) TextDecoration.lineThrough,
    if (wantOverline) TextDecoration.overline,
  ];
  if (parts.isEmpty) return base;
  if (parts.length == 1) return parts.single;
  return TextDecoration.combine(parts);
}

TextStyle _applySpanStyle(
  TextStyle? baseStyle,
  NvTextInputSpan? span, {
  required bool inComposing,
}) {
  final base = baseStyle ?? const TextStyle();
  if (span == null) {
    if (!inComposing) return base;
    return base.copyWith(
      decoration: _combineDecorations(
        base: base.decoration,
        underline: true,
        lineThrough: false,
      ),
    );
  }
  final underline = span.underline || inComposing;
  final strike = span.strikethrough;
  final decoration = (underline || strike)
      ? _combineDecorations(base: base.decoration, underline: underline, lineThrough: strike)
      : base.decoration;
  return base.copyWith(
    color: span.hasColor ? nvSpanRgbaColor(span.colorRgba) : null,
    backgroundColor: span.hasBackground ? nvSpanRgbaColor(span.backgroundRgba) : null,
    fontWeight: span.fontWeight > 0 ? nvSpanFontWeight(span.fontWeight) : null,
    fontStyle: span.italic ? FontStyle.italic : null,
    fontFamily: span.monospace ? 'monospace' : null,
    decoration: decoration,
  );
}

/// Builds a rich [TextSpan] for [text] with [spans] applied over clamped UTF-16 ranges and
/// optional IME [composing] underline preserved seamlessly across styled runs.
///
/// Returns `null` when [secure] is `true`, [spans] is absent/empty, [text] is empty, or no span
/// intersects [text] with visual styles (so callers can take the zero-overhead unstyled fast path).
TextSpan? buildTextInputStyledSpan({
  required String text,
  TextStyle? baseStyle,
  NvTextInputSpans? spans,
  bool secure = false,
  TextRange composing = TextRange.empty,
}) {
  if (secure || spans == null || spans.isEmpty || text.isEmpty) {
    return null;
  }

  final clamped = <(int, int, NvTextInputSpan)>[];
  spans.forEachClamped(text, (span, start, end) {
    if (span.hasStyle) {
      clamped.add((start, end, span));
    }
  });
  if (clamped.isEmpty) {
    return null;
  }

  final hasComposing = composing.isValid && !composing.isCollapsed;
  final compStart = hasComposing ? composing.start.clamp(0, text.length) : -1;
  final compEnd = hasComposing ? composing.end.clamp(compStart, text.length) : -1;
  final activeComposing = hasComposing && compStart < compEnd;

  // Collect sorted unique segment boundaries in [0, text.length].
  final cuts = <int>[0, text.length];
  for (final (s, e, _) in clamped) {
    cuts
      ..add(s)
      ..add(e);
  }
  if (activeComposing) {
    cuts
      ..add(compStart)
      ..add(compEnd);
  }
  cuts.sort();

  final children = <InlineSpan>[];
  var spanIdx = 0;
  for (var i = 0; i + 1 < cuts.length; i++) {
    final segStart = cuts[i];
    final segEnd = cuts[i + 1];
    if (segEnd <= segStart) continue;

    while (spanIdx < clamped.length && clamped[spanIdx].$2 <= segStart) {
      spanIdx++;
    }
    final activeSpan = (spanIdx < clamped.length && clamped[spanIdx].$1 <= segStart && clamped[spanIdx].$2 >= segEnd)
        ? clamped[spanIdx].$3
        : null;
    final inComposing = activeComposing && segStart >= compStart && segEnd <= compEnd;

    final slice = text.substring(segStart, segEnd);
    if (activeSpan == null && !inComposing) {
      children.add(TextSpan(text: slice));
    } else {
      children.add(
        TextSpan(
          text: slice,
          style: _applySpanStyle(baseStyle, activeSpan, inComposing: inComposing),
        ),
      );
    }
  }

  return TextSpan(style: baseStyle, children: children);
}

/// [TextEditingController] that renders canonical [NvTextInputSpans] in [buildTextSpan] while
/// preserving selection, IME composing underlines, and zero-overhead delegation when unstyled or
/// masked (`secure`).
final class NvRichTextEditingController extends TextEditingController {
  NvRichTextEditingController({
    super.text,
    NvTextInputSpans? spans,
    bool secure = false,
  })  : _spans = spans,
        _secure = secure;

  NvRichTextEditingController.fromValue(
    super.value, {
    NvTextInputSpans? spans,
    bool secure = false,
  })  : _spans = spans,
        _secure = secure,
        super.fromValue();

  NvTextInputSpans? _spans;
  bool _secure;

  /// Current decoded rich spans (`null` when unstyled).
  NvTextInputSpans? get spans => _spans;

  /// Whether password masking is active (strictly suppresses rich spans).
  bool get secure => _secure;

  /// Updates rich spans and security state. Pass `notify: false` when synchronizing inside
  /// `State.didUpdateWidget` so `EditableText` picks up the new spans on the imminent build pass
  /// without firing `notifyListeners()` mid-build.
  void updateSpans(
    NvTextInputSpans? spans, {
    required bool secure,
    bool notify = true,
  }) {
    if (_spans == spans && _secure == secure) return;
    _spans = spans;
    _secure = secure;
    if (notify) {
      notifyListeners();
    }
  }

  @override
  TextSpan buildTextSpan({
    required BuildContext context,
    TextStyle? style,
    required bool withComposing,
  }) {
    if (_secure || _spans == null || _spans!.isEmpty || text.isEmpty) {
      return super.buildTextSpan(context: context, style: style, withComposing: withComposing);
    }
    final composing = withComposing && value.isComposingRangeValid ? value.composing : TextRange.empty;
    final styled = buildTextInputStyledSpan(
      text: text,
      baseStyle: style,
      spans: _spans,
      secure: _secure,
      composing: composing,
    );
    return styled ?? super.buildTextSpan(context: context, style: style, withComposing: withComposing);
  }
}
