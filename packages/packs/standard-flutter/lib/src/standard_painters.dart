/// Standard Flutter pack painter registration: composes `packages/backends/flutter`'s module-free
/// [NveScenePainter] with all standard component table painters (`canvas`, `svg`, `toggle`,
/// `gauge`, `progress`, `date-text`, `charts`) and layer painters (`blur`).
library;

import 'package:nve_blur_flutter/nve_blur_flutter.dart';
import 'package:nve_canvas_flutter/nve_canvas_flutter.dart';
import 'package:nve_charts_flutter/nve_charts_flutter.dart';
import 'package:nve_date_text_flutter/nve_date_text_flutter.dart';
import 'package:nve_flutter/nve_flutter.dart'
    hide ImageTable, NveAutofillHint, NveImageFit, NveImageSampling, NveInputKind, NveInputMode, TextInputTable;
import 'package:nve_gauge_flutter/nve_gauge_flutter.dart';
import 'package:nve_image_flutter/nve_image_flutter.dart';
import 'package:nve_progress_flutter/nve_progress_flutter.dart';
import 'package:nve_svg_flutter/nve_svg_flutter.dart';
import 'package:nve_text_input_flutter/nve_text_input_flutter.dart';
import 'package:nve_toggle_flutter/nve_toggle_flutter.dart';

/// Appends the standard component [NveTablePainter]s onto [target].
void registerStandardFlutterPainters(
  List<NveTablePainter> target, {
  NveSceneImageCache? imageCache,
  NveDrawListPainter? drawListPainter,
  NveSvgPicturePainter? svgPicturePainter,
  NveChartPainter? chartPainter,
  int Function()? nowEpochSeconds,
}) {
  target.addAll(<NveTablePainter>[
    NveImageTablePainter(imageCache),
    NveCanvasTablePainter(drawListPainter),
    NveSvgTablePainter(svgPicturePainter),
    NveToggleTablePainter(),
    NveGaugeTablePainter(),
    NveProgressTablePainter(nowEpochSeconds: nowEpochSeconds),
    NveDateTextTablePainter(nowEpochSeconds: nowEpochSeconds),
    NveChartTablePainter(chartPainter),
    NveTextInputTablePainter(),
  ]);
}

/// Appends the standard component [NveTableLayerPainter]s (`nve.blur_surface`) onto [target].
void registerStandardFlutterLayerPainters(List<NveTableLayerPainter> target) {
  target.add(NveBlurTableLayerPainter());
}

/// Appends the standard interactive [NveTableOverlay]s (`nve.text_input`) onto [target].
void registerStandardFlutterOverlays(List<NveTableOverlay<NveOverlayNodeSnapshot>> target) {
  target.add(const NveTextInputFlutterOverlay());
}

/// Builds the standard list of interactive Flutter [NveTableOverlay]s (`nve.text_input`),
/// optionally followed by [extra].
List<NveTableOverlay<NveOverlayNodeSnapshot>> standardFlutterOverlays({
  Iterable<NveTableOverlay<NveOverlayNodeSnapshot>> extra = const <NveTableOverlay<NveOverlayNodeSnapshot>>[],
}) {
  final overlays = <NveTableOverlay<NveOverlayNodeSnapshot>>[];
  registerStandardFlutterOverlays(overlays);
  overlays.addAll(extra);
  return overlays;
}

/// Builds the standard list of Flutter component [NveTablePainter]s, optionally followed by [extra].
List<NveTablePainter> standardFlutterTablePainters({
  NveSceneImageCache? imageCache,
  NveDrawListPainter? drawListPainter,
  NveSvgPicturePainter? svgPicturePainter,
  NveChartPainter? chartPainter,
  int Function()? nowEpochSeconds,
  Iterable<NveTablePainter> extra = const <NveTablePainter>[],
}) {
  final painters = <NveTablePainter>[];
  registerStandardFlutterPainters(
      painters,
      imageCache: imageCache, drawListPainter: drawListPainter, svgPicturePainter: svgPicturePainter,
      chartPainter: chartPainter, nowEpochSeconds: nowEpochSeconds);
  painters.addAll(extra);
  return painters;
}

/// Builds the standard list of Flutter component [NveTableLayerPainter]s (`nve.blur_surface`),
/// optionally followed by [extra] (such as an opt-in `CameraTextureLayerPainter`).
List<NveTableLayerPainter> standardFlutterLayerPainters({
  Iterable<NveTableLayerPainter> extra = const <NveTableLayerPainter>[],
}) {
  final painters = <NveTableLayerPainter>[];
  registerStandardFlutterLayerPainters(painters);
  painters.addAll(extra);
  return painters;
}

/// Constructs a caller-owned [NveScenePainter] pre-registered with all standard Flutter component
/// table and layer painters plus any optional extras.
///
/// The caller owns the returned painter and must call [NveScenePainter.dispose] so cached
/// `TextPainter`s and decoded GPU `ui.Image`s are released. For widget trees where the view should
/// manage disposal automatically, pass `tablePainters: standardFlutterTablePainters()` and
/// `layerPainters: standardFlutterLayerPainters()` to [NveCanvasView] or [NvePairedSurface].
NveScenePainter createStandardFlutterScenePainter({
  NveSceneImageCache? imageCache,
  NveDrawListPainter? drawListPainter,
  NveSvgPicturePainter? svgPicturePainter,
  NveChartPainter? chartPainter,
  int Function()? nowEpochSeconds,
  Iterable<NveTablePainter> extraTablePainters = const <NveTablePainter>[],
  List<NveTableLayerPainter>? layerPainters,
  Iterable<NveTableLayerPainter> extraLayerPainters = const <NveTableLayerPainter>[],
}) {
  assert(layerPainters == null || extraLayerPainters.isEmpty, 'Pass either layerPainters or extraLayerPainters, not both.');
  return NveScenePainter(
    tablePainters: standardFlutterTablePainters(
        imageCache: imageCache, drawListPainter: drawListPainter, svgPicturePainter: svgPicturePainter,
        chartPainter: chartPainter, nowEpochSeconds: nowEpochSeconds, extra: extraTablePainters),
    layerPainters: layerPainters ?? standardFlutterLayerPainters(extra: extraLayerPainters),
  );
}
