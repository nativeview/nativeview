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

/// Constructs an [NveScenePainter] pre-registered with the standard Flutter component painters
/// (`nve.canvas` + `nve.svg`) plus any optional [extraTablePainters] and [layerPainters].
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
