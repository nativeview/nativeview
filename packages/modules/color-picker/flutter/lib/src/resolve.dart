/// Shared `nv.color_picker` scene-row readers used by [NvColorPickerFlutterOverlay] and
/// [NvColorPickerTablePainter].
library;

import 'package:nativeview_color_picker_dart/nativeview_color_picker_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Decoded `nv.color_picker` row merged with `Interaction`, `Visual`, `Typography`, and `Accessibility`.
final class NvColorPickerDecodedNode {
  const NvColorPickerDecodedNode({
    required this.valueRgba,
    required this.supportsAlpha,
    required this.label,
    required this.chrome,
    required this.style,
    required this.hasTint,
  });

  final int valueRgba;
  final bool supportsAlpha;
  final String label;
  final NvControlChrome chrome;
  final NvResolvedColorPickerStyle style;
  final bool hasTint;

  bool get isRtl => chrome.isRtl;
  double get fontSize => chrome.fontSize;
  int get fontWeight => chrome.fontWeight;
  bool get pointerEventsNone => chrome.pointerEventsNone;
  String get a11yLabel => chrome.a11yLabel;
  String get a11yHint => chrome.a11yHint;
  int get colorScheme => chrome.colorScheme;
  bool get hasExplicitTextColor => chrome.hasExplicitTextColor;

  int get effectiveValueRgba => normalizeColorAlpha(valueRgba, supportsAlpha: supportsAlpha);
  String get hexLabel => formatPickerHex(valueRgba, supportsAlpha: supportsAlpha);
}

/// Reads `nv.color_picker` together with `nv.visual`, `nv.typography`, `nv.accessibility`,
/// and ancestor `nv.interaction`.
NvColorPickerDecodedNode decodeColorPickerNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final chrome = nvReadControlChrome(
    s,
    index,
    visual: tree.visual,
    interaction: tree.interaction,
    coreDisabledOverride: coreDisabledOverride,
    defaultFontSize: 12.0,
    defaultFontWeight: 500,
  );
  final tintRgba = table.optColor(row, ColorPickerTable.tint)?.packed;
  return NvColorPickerDecodedNode(
    valueRgba: table.color(row, ColorPickerTable.value).packed,
    supportsAlpha: table.boolean(row, ColorPickerTable.supportsAlpha),
    label: s.str(table, row, ColorPickerTable.label),
    chrome: chrome,
    style: chrome.resolveStyle(
      resolveColorPickerStyle,
      disabled: table.boolean(row, ColorPickerTable.disabled),
      tintRgba: tintRgba,
    ),
    hasTint: tintRgba != null,
  );
}
