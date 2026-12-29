/// Shared `nv.date_picker` scene-row readers used by [NvDatePickerFlutterOverlay] and
/// [NvDatePickerTablePainter] so visual-child deferral, ancestor `Interaction.disabled` /
/// `pointerEvents` inheritance, accessibility metadata, and `Visual` / `Typography` override
/// resolution stay identical across live widget overlays and canvas painting.
library;

import 'package:nativeview_date_picker_dart/nativeview_date_picker_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Decoded `nv.date_picker` row merged with `Interaction`, `Visual`, `Typography`, and `Accessibility`.
final class NvDatePickerDecodedNode {
  const NvDatePickerDecodedNode({
    required this.value,
    required this.min,
    required this.max,
    required this.placeholder,
    required this.label,
    required this.chrome,
    required this.style,
    required this.hasTint,
  });

  final int value;
  final int min;
  final int max;
  final String placeholder;
  final String label;
  final NvControlChrome chrome;
  final NvResolvedDatePickerStyle style;
  final bool hasTint;

  bool get isRtl => chrome.isRtl;
  double get fontSize => chrome.fontSize;
  int get fontWeight => chrome.fontWeight;
  bool get pointerEventsNone => chrome.pointerEventsNone;
  String get a11yLabel => chrome.a11yLabel;
  String get a11yHint => chrome.a11yHint;
  int get colorScheme => chrome.colorScheme;
  bool get hasExplicitTextColor => chrome.hasExplicitTextColor;

  String? get formattedDate => formatIsoDate(value);

  String get displayText => formattedDate ?? placeholder;
}

/// Reads `nv.date_picker` together with `nv.visual`, `nv.typography`, `nv.accessibility`, and
/// ancestor `nv.interaction.disabled` / `pointerEvents`.
NvDatePickerDecodedNode decodeDatePickerNode(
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
  );
  final tintRgba = table.optColor(row, DatePickerTable.tint)?.packed;
  return NvDatePickerDecodedNode(
    value: table.i32(row, DatePickerTable.value),
    min: table.i32(row, DatePickerTable.min),
    max: table.i32(row, DatePickerTable.max),
    placeholder: s.str(table, row, DatePickerTable.placeholder),
    label: s.str(table, row, DatePickerTable.label),
    chrome: chrome,
    style: chrome.resolveStyle(
      resolveDatePickerStyle,
      disabled: table.boolean(row, DatePickerTable.disabled),
      tintRgba: tintRgba,
    ),
    hasTint: tintRgba != null,
  );
}
