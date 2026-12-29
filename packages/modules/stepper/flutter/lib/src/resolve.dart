/// Shared `nv.stepper` scene-row readers used by [NvStepperFlutterOverlay] and
/// [NvStepperTablePainter] (100% web-safe).
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_stepper_dart/nativeview_stepper_dart.dart';

/// Decoded `nv.stepper` row merged with `Interaction`, `Visual`, `Typography`, and `Accessibility`.
final class NvStepperDecodedNode {
  const NvStepperDecodedNode({
    required this.row,
    required this.chrome,
    required this.style,
  });

  final NvStepperRow row;
  final NvControlChrome chrome;
  final NvResolvedStepperStyle style;

  bool get isRtl => chrome.isRtl;
  bool get pointerEventsNone => chrome.pointerEventsNone;
  String get a11yLabel => chrome.a11yLabel;
  String get a11yHint => chrome.a11yHint;
  int get colorScheme => chrome.colorScheme;
  bool get hasTint => row.tintRgba != null;
  bool get hasExplicitTextColor => chrome.hasExplicitTextColor;
}

/// Reads `nv.stepper` together with `nv.visual`, `nv.typography`, `nv.accessibility`, and
/// ancestor `nv.interaction.disabled` / `pointerEvents`.
NvStepperDecodedNode decodeStepperNode(
  NvSceneTree tree,
  TableReader table,
  int rowIndex,
  int index, {
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final row = readStepperRow(s, table, rowIndex);
  final chrome = nvReadControlChrome(
    s,
    index,
    visual: tree.visual,
    interaction: tree.interaction,
    coreDisabledOverride: coreDisabledOverride,
    readFontMetrics: false,
  );
  return NvStepperDecodedNode(
    row: row,
    chrome: chrome,
    style: resolveStepperStyle(
      disabled: row.disabled,
      coreDisabled: chrome.coreDisabled,
      tintRgba: row.tintRgba,
      visBackgroundRgba: chrome.visBg,
      visBorderColorRgba: chrome.visBorderColor,
      visBorderWidth: chrome.visBorderWidth,
      visBorderRadius: chrome.visBorderRadius,
      explicitZeroRadius: chrome.explicitZeroRadius,
      explicitGlyphRgba: chrome.explicitTextRgba,
      explicitOpacity: chrome.explicitOpacity,
      dark: chrome.isDark,
    ),
  );
}
