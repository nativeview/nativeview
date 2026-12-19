/// Standard Flutter pack painter registration: composes `packages/backends/flutter`'s module-free
/// [NvScenePainter] with all Wave 1 standard component table painters (`image`, `svg`, `toggle`,
/// `gauge`, `progress`, `date-text`, `charts`, `text-input`) and interactive overlays.
library;

import 'package:nativeview_button_flutter/nativeview_button_flutter.dart';
import 'package:nativeview_canvas_flutter/nativeview_canvas_flutter.dart';
import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';
import 'package:nativeview_checkbox_flutter/nativeview_checkbox_flutter.dart';
import 'package:nativeview_color_picker_flutter/nativeview_color_picker_flutter.dart';
import 'package:nativeview_date_picker_flutter/nativeview_date_picker_flutter.dart';
import 'package:nativeview_date_text_flutter/nativeview_date_text_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_gauge_flutter/nativeview_gauge_flutter.dart';
import 'package:nativeview_glass_flutter/nativeview_glass_flutter.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';
import 'package:nativeview_lottie_flutter/nativeview_lottie_flutter.dart';
import 'package:nativeview_native_component_flutter/nativeview_native_component_flutter.dart';
import 'package:nativeview_particles_flutter/nativeview_particles_flutter.dart';
import 'package:nativeview_progress_flutter/nativeview_progress_flutter.dart';
import 'package:nativeview_segmented_control_flutter/nativeview_segmented_control_flutter.dart';
import 'package:nativeview_select_flutter/nativeview_select_flutter.dart';
import 'package:nativeview_shader_flutter/nativeview_shader_flutter.dart';
import 'package:nativeview_slider_flutter/nativeview_slider_flutter.dart';
import 'package:nativeview_stepper_flutter/nativeview_stepper_flutter.dart';
import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';
import 'package:nativeview_text_input_flutter/nativeview_text_input_flutter.dart';
import 'package:nativeview_time_picker_flutter/nativeview_time_picker_flutter.dart';
import 'package:nativeview_toggle_flutter/nativeview_toggle_flutter.dart';
import 'package:nativeview_video_flutter/nativeview_video_flutter.dart';
import 'package:nativeview_webview_flutter/nativeview_webview_flutter.dart';

/// Appends the standard component [NvTablePainter]s onto [target].
void registerStandardFlutterPainters(
  List<NvTablePainter> target, {
  NvSceneImageCache? imageCache,
  NvSvgPicturePainter? svgPicturePainter,
  NvChartPainter? chartPainter,
  int Function()? nowEpochSeconds,
}) {
  target.addAll(<NvTablePainter>[
    NvImageTablePainter(imageCache),
    NvSvgTablePainter(svgPicturePainter),
    NvCanvasTablePainter(),
    NvShaderTablePainter(),
    NvParticlesTablePainter(),
    NvLottieTablePainter(),
    NvToggleTablePainter(),
    NvGaugeTablePainter(),
    NvProgressTablePainter(nowEpochSeconds: nowEpochSeconds),
    NvDateTextTablePainter(nowEpochSeconds: nowEpochSeconds),
    NvChartTablePainter(chartPainter),
    NvTextInputTablePainter(),
    NvButtonTablePainter(),
    NvCheckboxTablePainter(),
    NvSliderTablePainter(),
    NvSelectTablePainter(),
    NvDatePickerTablePainter(),
    NvSegmentedControlTablePainter(),
    NvColorPickerTablePainter(),
    NvTimePickerTablePainter(),
    NvStepperTablePainter(),
  ]);
}

/// Appends the standard component [NvTableLayerPainter]s onto [target].
void registerStandardFlutterLayerPainters(List<NvTableLayerPainter> target) {
  target.add(NvGlassTableLayerPainter());
}

/// Appends the standard interactive [NvTableOverlay]s onto [target] (plus optional
/// [webViewHost] / [videoHost] platform-view overlays when provided).
void registerStandardFlutterOverlays(
  List<NvTableOverlay<NvOverlayNodeSnapshot>> target, {
  int Function()? nowEpochSeconds,
  NvWebViewHost? webViewHost,
  NvVideoHost? videoHost,
}) {
  target.addAll(<NvTableOverlay<NvOverlayNodeSnapshot>>[
    const NvTextInputFlutterOverlay(),
    const NvButtonFlutterOverlay(),
    const NvPressableFlutterOverlay(),
    const NvToggleFlutterOverlay(),
    NvProgressFlutterOverlay(nowEpochSeconds: nowEpochSeconds),
    const NvCheckboxFlutterOverlay(),
    const NvSliderFlutterOverlay(),
    const NvSelectFlutterOverlay(),
    const NvDatePickerFlutterOverlay(),
    const NvSegmentedControlFlutterOverlay(),
    const NvColorPickerFlutterOverlay(),
    const NvTimePickerFlutterOverlay(),
    const NvStepperFlutterOverlay(),
    const NvNativeComponentFlutterOverlay(),
  ]);
  if (webViewHost != null) target.add(NvWebViewTableOverlay(host: webViewHost));
  if (videoHost != null) target.add(NvVideoPlayerTableOverlay(host: videoHost));
}

/// Builds the standard list of interactive Flutter [NvTableOverlay]s, optionally followed by [extra].
List<NvTableOverlay<NvOverlayNodeSnapshot>> standardFlutterOverlays({
  int Function()? nowEpochSeconds,
  NvWebViewHost? webViewHost,
  NvVideoHost? videoHost,
  Iterable<NvTableOverlay<NvOverlayNodeSnapshot>> extra = const <NvTableOverlay<NvOverlayNodeSnapshot>>[],
}) {
  final overlays = <NvTableOverlay<NvOverlayNodeSnapshot>>[];
  registerStandardFlutterOverlays(
    overlays,
    nowEpochSeconds: nowEpochSeconds,
    webViewHost: webViewHost,
    videoHost: videoHost,
  );
  overlays.addAll(extra);
  return overlays;
}

/// Builds the standard list of Flutter component [NvTablePainter]s, optionally followed by [extra].
List<NvTablePainter> standardFlutterTablePainters({
  NvSceneImageCache? imageCache,
  NvSvgPicturePainter? svgPicturePainter,
  NvChartPainter? chartPainter,
  int Function()? nowEpochSeconds,
  Iterable<NvTablePainter> extra = const <NvTablePainter>[],
}) {
  final painters = <NvTablePainter>[];
  registerStandardFlutterPainters(
      painters,
      imageCache: imageCache, svgPicturePainter: svgPicturePainter,
      chartPainter: chartPainter, nowEpochSeconds: nowEpochSeconds);
  painters.addAll(extra);
  return painters;
}

/// Builds the standard list of Flutter component [NvTableLayerPainter]s, optionally followed by
/// [extra] (such as an opt-in `CameraTextureLayerPainter`).
List<NvTableLayerPainter> standardFlutterLayerPainters({
  Iterable<NvTableLayerPainter> extra = const <NvTableLayerPainter>[],
}) {
  final painters = <NvTableLayerPainter>[];
  registerStandardFlutterLayerPainters(painters);
  painters.addAll(extra);
  return painters;
}

/// Constructs a caller-owned [NvScenePainter] pre-registered with all standard Flutter component
/// table and layer painters plus any optional extras.
///
/// The caller owns the returned painter and must call [NvScenePainter.dispose] so cached
/// `TextPainter`s and decoded GPU `ui.Image`s are released. For widget trees where the view should
/// manage disposal automatically, pass `tablePainters: standardFlutterTablePainters()` and
/// `layerPainters: standardFlutterLayerPainters()` to [NvCanvasView] or [NvPairedSurface].
NvScenePainter createStandardFlutterScenePainter({
  NvSceneImageCache? imageCache,
  NvSvgPicturePainter? svgPicturePainter,
  NvChartPainter? chartPainter,
  int Function()? nowEpochSeconds,
  Iterable<NvTablePainter> extraTablePainters = const <NvTablePainter>[],
  List<NvTableLayerPainter>? layerPainters,
  Iterable<NvTableLayerPainter> extraLayerPainters = const <NvTableLayerPainter>[],
}) {
  assert(layerPainters == null || extraLayerPainters.isEmpty, 'Pass either layerPainters or extraLayerPainters, not both.');
  return NvScenePainter(
    tablePainters: standardFlutterTablePainters(
        imageCache: imageCache, svgPicturePainter: svgPicturePainter,
        chartPainter: chartPainter, nowEpochSeconds: nowEpochSeconds, extra: extraTablePainters),
    layerPainters: layerPainters ?? standardFlutterLayerPainters(extra: extraLayerPainters),
  );
}
