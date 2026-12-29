/// Shared `nv.time_picker` scene-row readers used by [NvTimePickerFlutterOverlay] and
/// [NvTimePickerTablePainter] (100% web-safe).
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_time_picker_dart/nativeview_time_picker_dart.dart';

/// Decoded `nv.time_picker` row merged with `Interaction`, `Visual`, `Typography`, and `Accessibility`.
final class NvTimePickerDecodedNode {
  const NvTimePickerDecodedNode({
    required this.row,
    required this.chrome,
    required this.style,
  });

  final NvTimePickerRow row;
  final NvControlChrome chrome;
  final NvResolvedTimePickerStyle style;

  bool get isRtl => chrome.isRtl;
  double get fontSize => chrome.fontSize;
  int get fontWeight => chrome.fontWeight;
  bool get pointerEventsNone => chrome.pointerEventsNone;
  String get a11yLabel => chrome.a11yLabel;
  String get a11yHint => chrome.a11yHint;
  int get colorScheme => chrome.colorScheme;
  bool get hasTint => row.tintRgba != null;
  bool get hasExplicitTextColor => chrome.hasExplicitTextColor;

  String? get formattedTime => row.formattedDisplay;
  String get displayText => formattedTime ?? row.placeholder;
}

/// Reads `nv.time_picker` together with `nv.visual`, `nv.typography`, `nv.accessibility`, and
/// ancestor `nv.interaction.disabled` / `pointerEvents`.
NvTimePickerDecodedNode decodeTimePickerNode(
  NvSceneTree tree,
  TableReader table,
  int rowIndex,
  int index, {
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final row = readTimePickerRow(s, table, rowIndex);
  final chrome = nvReadControlChrome(
    s,
    index,
    visual: tree.visual,
    interaction: tree.interaction,
    coreDisabledOverride: coreDisabledOverride,
  );
  return NvTimePickerDecodedNode(
    row: row,
    chrome: chrome,
    style: chrome.resolveStyle(
      resolveTimePickerStyle,
      disabled: row.disabled,
      tintRgba: row.tintRgba,
    ),
  );
}
