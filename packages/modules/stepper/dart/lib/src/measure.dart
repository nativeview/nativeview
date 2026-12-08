/// Pure-Dart intrinsic leaf measurement for standalone `nv.stepper` nodes (VM and Web safe).
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_stepper_policy.generated.dart';

/// Measures a standalone `nv.stepper` leaf content box from [NvStepperPolicy], returning
/// `null` when visual children exist.
NvLeafMeasureSize? measureStepperLeaf(NvLeafMeasureInput input) {
  if (input.hasVisualChildren) return null;
  return input.measureClampedBox(
    NvStepperPolicy.stepperDefaultWidthPx.toDouble(),
    NvStepperPolicy.stepperDefaultHeightPx.toDouble(),
    minWidth: NvStepperPolicy.stepperMinWidthPx.toDouble(),
  );
}
