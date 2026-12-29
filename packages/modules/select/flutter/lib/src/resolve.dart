/// Shared `nv.select` scene-row readers used by [NvSelectFlutterOverlay] and
/// [NvSelectTablePainter] so visual-child deferral, options resource decoding, ancestor
/// `Interaction.disabled` / `pointerEvents` inheritance, accessibility metadata, and `Visual` /
/// `Typography` override resolution stay identical across live widget overlays and canvas painting.
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_select_dart/nativeview_select_dart.dart';

/// Decoded `nv.select` row merged with decoded options, `Interaction`, `Visual`, `Typography`,
/// and `Accessibility`.
final class NvSelectDecodedNode {
  const NvSelectDecodedNode({
    required this.options,
    required this.selectedIndex,
    required this.placeholder,
    required this.label,
    required this.chrome,
    required this.style,
    required this.hasTint,
  });

  final List<NvSelectOption> options;
  final int selectedIndex;
  final String placeholder;
  final String label;
  final NvControlChrome chrome;
  final NvResolvedSelectStyle style;
  final bool hasTint;

  bool get isRtl => chrome.isRtl;
  double get fontSize => chrome.fontSize;
  int get fontWeight => chrome.fontWeight;
  bool get pointerEventsNone => chrome.pointerEventsNone;
  String get a11yLabel => chrome.a11yLabel;
  String get a11yHint => chrome.a11yHint;
  int get colorScheme => chrome.colorScheme;
  bool get hasExplicitTextColor => chrome.hasExplicitTextColor;

  bool get hasValidSelection => selectedIndex >= 0 && selectedIndex < options.length;

  String get displayText => hasValidSelection ? options[selectedIndex].label : placeholder;
}

/// Reads `nv.select` together with `nv.res.select_options`, `nv.visual`, `nv.typography`,
/// `nv.accessibility`, and ancestor `nv.interaction.disabled` / `pointerEvents`.
NvSelectDecodedNode decodeSelectNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  NvSceneResources? resources,
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final optionsId = table.resource(row, SelectTable.options);
  final rawBytes = optionsId == 0
      ? null
      : (resources ?? tree.resources)?.payload(optionsId, expectedKind: SelectTable.optionsResourceKind);
  final chrome = nvReadControlChrome(
    s,
    index,
    visual: tree.visual,
    interaction: tree.interaction,
    coreDisabledOverride: coreDisabledOverride,
  );
  final tintRgba = table.optColor(row, SelectTable.tint)?.packed;
  return NvSelectDecodedNode(
    options: rawBytes == null
        ? const <NvSelectOption>[]
        : (decodeSelectOptions(rawBytes) ?? const <NvSelectOption>[]),
    selectedIndex: table.i32(row, SelectTable.selectedIndex),
    placeholder: s.str(table, row, SelectTable.placeholder),
    label: s.str(table, row, SelectTable.label),
    chrome: chrome,
    style: chrome.resolveStyle(
      resolveSelectStyle,
      disabled: table.boolean(row, SelectTable.disabled),
      tintRgba: tintRgba,
    ),
    hasTint: tintRgba != null,
  );
}
