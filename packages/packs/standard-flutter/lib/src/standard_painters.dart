/// Standard Flutter pack painter registration: composes `packages/backends/flutter`'s module-free
/// [NveScenePainter] with the evicted `nve.canvas` ([NveCanvasTablePainter]) and `nve.svg`
/// ([NveSvgTablePainter]) module leaves.
library;

import 'package:nve_canvas_flutter/nve_canvas_flutter.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_svg_flutter/nve_svg_flutter.dart';

/// Appends the standard component table painters ([NveCanvasTablePainter] and
/// [NveSvgTablePainter]) onto [target].
void registerStandardFlutterPainters(
  List<NveTablePainter> target, {
  NveDrawListPainter? drawListPainter,
  NveSvgPicturePainter? svgPicturePainter,
}) {
  target.add(NveCanvasTablePainter(drawListPainter));
  target.add(NveSvgTablePainter(svgPicturePainter));
}

/// Builds the standard list of Flutter component [NveTablePainter]s (`nve.canvas` + `nve.svg`),
/// optionally followed by [extra] module painters.
List<NveTablePainter> standardFlutterTablePainters({
  NveDrawListPainter? drawListPainter,
  NveSvgPicturePainter? svgPicturePainter,
  Iterable<NveTablePainter> extra = const <NveTablePainter>[],
}) {
  final painters = <NveTablePainter>[];
  registerStandardFlutterPainters(
    painters,
    drawListPainter: drawListPainter,
    svgPicturePainter: svgPicturePainter,
  );
  painters.addAll(extra);
  return painters;
}

/// Constructs a caller-owned [NveScenePainter] pre-registered with the standard Flutter component
/// painters (`nve.canvas` + `nve.svg`) plus any optional [extraTablePainters] and [layerPainters].
///
/// The caller owns the returned painter and must call [NveScenePainter.dispose] (for example in
/// `State.dispose`) so cached `TextPainter`s and decoded GPU `ui.Image`s are released. For widget
/// trees where the view should manage disposal automatically, pass
/// `tablePainters: standardFlutterTablePainters()` to [NveCanvasView] or [NvePairedSurface].
NveScenePainter createStandardFlutterScenePainter({
  NveSceneImageCache? imageCache,
  NveDrawListPainter? drawListPainter,
  NveSvgPicturePainter? svgPicturePainter,
  Iterable<NveTablePainter> extraTablePainters = const <NveTablePainter>[],
  List<NveTableLayerPainter>? layerPainters,
}) =>
    NveScenePainter(
      imageCache: imageCache,
      tablePainters: standardFlutterTablePainters(
        drawListPainter: drawListPainter,
        svgPicturePainter: svgPicturePainter,
        extra: extraTablePainters,
      ),
      layerPainters: layerPainters,
    );
