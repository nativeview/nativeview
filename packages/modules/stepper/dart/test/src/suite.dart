import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_stepper_dart/nativeview_stepper_dart.dart';

final class StepperCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void eq(Object? actual, Object? expected, String label) {
    if (actual == expected) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected $expected, got $actual');
    }
  }

  void ok(bool cond, String label) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected true');
    }
  }
}

void runStepperSuite(StepperCheck c) {
  c.eq(StepperTable.key, Key64.of('nv.stepper'), 'table key');
  c.eq(StepperTable.eventChange, 0, 'event change');
  c.eq(StepperTable.eventCommit, 1, 'event commit');

  c.eq(normalizeStepperBounds(10.0, 2.0), (min: 2.0, max: 10.0), 'swap bounds');
  c.eq(normalizeStepperBounds(double.nan, 10.0), (min: 0.0, max: 0.0), 'nan bounds');
  c.eq(clampStepperValue(15.0, 0.0, 10.0), 10.0, 'clamp hi');
  c.eq(clampStepperValue(-5.0, 0.0, 10.0), 0.0, 'clamp lo');

  // Drift-free decimal grid stepping: 0.0..=1.0, step=0.1, wraps=true -> exact 1.0 then 0.0.
  var v = 0.0;
  for (var i = 0; i < 10; i++) {
    final next = stepStepperValue(v, 0.0, 1.0, 0.1, wraps: true, deltaSteps: 1);
    c.ok(next != null, 'step +0.1 #$i');
    v = next!;
  }
  c.eq(v, 1.0, 'exact 1.0 after 10 steps of 0.1');
  c.eq(stepStepperValue(v, 0.0, 1.0, 0.1, wraps: true, deltaSteps: 1), 0.0, 'wrap 1.0 -> 0.0');

  var vDown = 1.0;
  for (var i = 0; i < 10; i++) {
    final next = stepStepperValue(vDown, 0.0, 1.0, 0.1, wraps: true, deltaSteps: -1);
    c.ok(next != null, 'step -0.1 #$i');
    vDown = next!;
  }
  c.eq(vDown, 0.0, 'exact 0.0 after 10 steps of -0.1');
  c.eq(stepStepperValue(vDown, 0.0, 1.0, 0.1, wraps: true, deltaSteps: -1), 1.0, 'wrap 0.0 -> 1.0');

  // 0.1..=0.7, step=0.1, wraps=true from 0.6 -> exact 0.7 then 0.1.
  final hit07 = stepStepperValue(0.6, 0.1, 0.7, 0.1, wraps: true, deltaSteps: 1);
  c.ok(hit07 != null && (hit07 - 0.7).abs() < 1e-6, '0.6 -> 0.7');
  final wrap01 = stepStepperValue(hit07!, 0.1, 0.7, 0.1, wraps: true, deltaSteps: 1);
  c.ok(wrap01 != null && (wrap01 - 0.1).abs() < 1e-6, '0.7 -> 0.1');

  // step > max - min (0..=10, step=20, wraps=true): boundary stepping & wrapping agree.
  c.eq(canIncrementStepper(0.0, 0.0, 10.0, wraps: true), true, 'step>span canInc');
  c.eq(canDecrementStepper(0.0, 0.0, 10.0, wraps: true), true, 'step>span canDec');
  c.eq(stepStepperValue(0.0, 0.0, 10.0, 20.0, wraps: true, deltaSteps: 1), 10.0, 'step>span 0 -> 10');
  c.eq(stepStepperValue(10.0, 0.0, 10.0, 20.0, wraps: true, deltaSteps: 1), 0.0, 'step>span 10 -> 0');
  c.eq(stepStepperValue(0.0, 0.0, 10.0, 20.0, wraps: true, deltaSteps: -1), 10.0, 'step>span 0 -> 10 dec');
  c.eq(stepStepperValue(10.0, 0.0, 10.0, 20.0, wraps: true, deltaSteps: -1), 0.0, 'step>span 10 -> 0 dec');

  // NaN / +-inf and f32-overflowing/underflowing f64 inputs (1e39, 1e-46) match Rust f32 semantics.
  c.eq(normalizeStepperBounds(double.infinity, 10.0), (min: 0.0, max: 0.0), 'inf bounds');
  c.eq(normalizeStepperBounds(0.0, 1e39), (min: 0.0, max: 0.0), 'f32 overflow max -> (0,0)');
  c.eq(normalizeStepperStep(double.nan), 1.0, 'nan step');
  c.eq(normalizeStepperStep(double.infinity), 1.0, 'inf step');
  c.eq(normalizeStepperStep(1e39), 1.0, 'f32 overflow step -> 1.0');
  c.eq(normalizeStepperStep(1e-46), 1.0, 'f32 underflow step -> 1.0');
  c.eq(clampStepperValue(1e39, 2.0, 10.0), 2.0, 'f32 overflow value -> lo');
  c.eq(stepStepperValue(5.0, 0.0, 10.0, 1e-46, wraps: false, deltaSteps: 1), 6.0, 'subnormal step falls back to 1');
  c.eq(stepStepperValue(5.0, 0.0, 1e39, 1.0, wraps: true, deltaSteps: 1), null, 'overflow range returns null');

  // Non-wrapping boundaries return null.
  c.eq(stepStepperValue(0.0, 0.0, 10.0, 1.0, wraps: false, deltaSteps: -1), null, 'non-wrap min');
  c.eq(stepStepperValue(10.0, 0.0, 10.0, 1.0, wraps: false, deltaSteps: 1), null, 'non-wrap max');

  // Boundary flags.
  c.eq(canDecrementStepper(0.0, 0.0, 10.0, wraps: false), false, 'canDec at min');
  c.eq(canIncrementStepper(0.0, 0.0, 10.0, wraps: false), true, 'canInc at min');
  c.eq(canDecrementStepper(0.0, 0.0, 10.0, wraps: true), true, 'canDec wrap');
  c.eq(canIncrementStepper(5.0, 0.0, 10.0, disabled: true), false, 'disabled');

  // RTL nav keys.
  c.eq(resolveStepperNavKey('ArrowRight', 5.0, 0.0, 10.0, 1.0, isRtl: false), 6.0, 'ltr right');
  c.eq(resolveStepperNavKey('ArrowRight', 5.0, 0.0, 10.0, 1.0, isRtl: true), 4.0, 'rtl right');
  c.eq(resolveStepperNavKey('Home', 5.0, 0.0, 10.0, 1.0), 0.0, 'home');
  c.eq(resolveStepperNavKey('End', 5.0, 0.0, 10.0, 1.0), 10.0, 'end');

  // Payload codec.
  c.eq(encodeStepperValue(-0.0), encodeStepperValue(0.0), 'canonical -0.0');
  c.eq(decodeStepperValue(encodeStepperValue(2.5)), 2.5, 'decode 2.5');
  c.eq(decodeStepperValue(0x7FC00000), null, 'reject NaN');

  // Style & policy.
  final light = resolveStepperStyle(dark: false);
  final dark = resolveStepperStyle(dark: true, disabled: true);
  c.eq(light.surfaceRgba, NvStepperPolicy.stepperSurfaceRgba[0], 'light surface');
  c.eq(dark.surfaceRgba, NvStepperPolicy.stepperSurfaceRgba[1], 'dark surface');
  c.eq(dark.opacity, nvStepperDisabledOpacity, 'disabled opacity');

  // Leaf measurement & visual-children deferral.
  final bare = NvLeafMeasureInput(
    availWidthKind: nvAvailSpaceMaxContent,
    availHeightKind: nvAvailSpaceMaxContent,
  );
  final sz = measureStepperLeaf(bare);
  c.ok(sz != null, 'measureStepperLeaf non-null');
  c.eq(sz?.width, nvStepperDefaultWidth, 'measure width');
  c.eq(sz?.height, nvStepperDefaultHeight, 'measure height');
  c.eq(measureStepperLeaf(NvLeafMeasureInput(flags: nvLeafMeasureHasVisualChildren)), null, 'defer kids');
}
