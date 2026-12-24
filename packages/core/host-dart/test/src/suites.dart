import 'bin_codec_suite.dart';
import 'box_borders_suite.dart';
import 'check.dart';
import 'clip_geometry_suite.dart';
import 'close_key_press_suite.dart';
import 'resources_suite.dart';
import 'direct_batch_suite.dart';
import 'dynamic_value_suite.dart';
import 'event_batch_suite.dart';
import 'flat_record_suite.dart';
import 'generated_suite.dart';
import 'environment_suite.dart';
import 'leaf_measure_suite.dart';
import 'overlay_focus_restore_suite.dart';
import 'overlay_slab_suite.dart';
import 'runtime_scene_suite.dart';
import 'scene_builder_suite.dart';
import 'shown_width_suite.dart';
import 'table_scene_suite.dart';
import 'text_suite.dart';
import 'validation_cache_suite.dart';
import 'xxh64_suite.dart';

/// Runs every suite; identical on the Dart VM and when compiled to JavaScript.
Check runAll() {
  final c = Check();
  runXxh64(c);
  runBinCodec(c);
  runDynamicValue(c);
  runEventBatch(c);
  runTableScene(c);
  runSceneBuilder(c);
  runGenerated(c);
  runRuntimeScene(c);
  runValidationCache(c);
  runOverlaySlab(c);
  runOverlayFocusRestore(c);
  runCloseKeyPress(c);
  runClipGeometry(c);
  runLeafMeasure(c);
  runText(c);
  runCoreResources(c);
  runBoxBorders(c);
  runFlatRecords(c);
  runDirectBatch(c);
  runHostEnvironment(c);
  runShownWidth(c);
  return c;
}
