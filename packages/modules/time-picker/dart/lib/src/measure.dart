/// Pure-Dart intrinsic leaf measurement for standalone `nv.time_picker` nodes (VM and Web safe).
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_time_picker_policy.generated.dart';

/// Measures a standalone `nv.time_picker` leaf content box from [NvTimePickerPolicy], returning
/// `null` when visual children exist.
NvLeafMeasureSize? measureTimePickerLeaf(NvLeafMeasureInput input) {
  if (input.hasVisualChildren) return null;
  return input.measureClampedBox(
    NvTimePickerPolicy.timePickerDefaultWidthPx.toDouble(),
    NvTimePickerPolicy.timePickerDefaultHeightPx.toDouble(),
    minWidth: NvTimePickerPolicy.timePickerMinWidthPx.toDouble(),
  );
}
