/// Shared `nv.segmented_control` scene-row readers used by
/// [NvSegmentedControlFlutterOverlay] and [NvSegmentedControlTablePainter].
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_segmented_control_dart/nativeview_segmented_control_dart.dart';

/// Decoded `nv.segmented_control` row merged with options, `Interaction`, `Visual`,
/// `Typography`, and `Accessibility`.
final class NvSegmentedControlDecodedNode {
  const NvSegmentedControlDecodedNode({
    required this.options,
    required this.selectedIndex,
    required this.label,
    required this.chrome,
    required this.style,
    required this.tintRgba,
  });

  final List<NvSegmentOption> options;
  final int selectedIndex;
  final String label;
  final NvControlChrome chrome;
  final NvResolvedSegmentedControlStyle style;
  final int? tintRgba;

  bool get isRtl => chrome.isRtl;
  double get fontSize => chrome.fontSize;
  int get fontWeight => chrome.fontWeight;
  bool get pointerEventsNone => chrome.pointerEventsNone;
  String get a11yLabel => chrome.a11yLabel;
  String get a11yHint => chrome.a11yHint;
  int get colorScheme => chrome.colorScheme;
  bool get hasTint => tintRgba != null;
  bool get hasExplicitTextColor => chrome.hasExplicitTextColor;

  bool get hasValidSelection => selectedIndex >= 0 && selectedIndex < options.length;
}

/// Reads `nv.segmented_control` together with `nv.res.segmented_options`, `nv.visual`,
/// `nv.typography`, `nv.accessibility`, and ancestor `nv.interaction`.
NvSegmentedControlDecodedNode decodeSegmentedControlNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  NvSceneResources? resources,
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final optionsId = table.resource(row, SegmentedControlTable.options);
  final rawBytes = optionsId == 0
      ? null
      : (resources ?? tree.resources)?.payload(optionsId, expectedKind: SegmentedControlTable.optionsResourceKind);
  final chrome = nvReadControlChrome(
    s,
    index,
    visual: tree.visual,
    interaction: tree.interaction,
    coreDisabledOverride: coreDisabledOverride,
    defaultFontSize: 13.0,
    defaultFontWeight: 500,
  );
  final tintRgba = table.optColor(row, SegmentedControlTable.tint)?.packed;
  return NvSegmentedControlDecodedNode(
    options: rawBytes == null
        ? const <NvSegmentOption>[]
        : (decodeSegmentedOptions(rawBytes) ?? const <NvSegmentOption>[]),
    selectedIndex: table.i32(row, SegmentedControlTable.selectedIndex),
    label: s.str(table, row, SegmentedControlTable.label),
    chrome: chrome,
    style: chrome.resolveStyle(
      resolveSegmentedControlStyle,
      disabled: table.boolean(row, SegmentedControlTable.disabled),
      tintRgba: tintRgba,
    ),
    tintRgba: tintRgba,
  );
}
