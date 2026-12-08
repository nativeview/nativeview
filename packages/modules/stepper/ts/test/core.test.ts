import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Key64 } from '@nativeview/host';
import {
  NvStepperPolicy,
  StepperTable,
  canDecrementStepper,
  canIncrementStepper,
  clampStepperValue,
  decodeStepperValue,
  encodeStepperValue,
  normalizeStepperBounds,
  normalizeStepperStep,
  resolveStepperPolicyStyle,
  stepStepperValue,
} from '../index.ts';

test('Stepper table, policy, grid-aligned decimal stepping, and f32 payload codec', () => {
  assert.ok(StepperTable.key.equals(Key64.of('nv.stepper')));
  assert.equal(StepperTable.events.CHANGE, 0);
  assert.equal(StepperTable.events.COMMIT, 1);

  const light = resolveStepperPolicyStyle(false);
  const dark = resolveStepperPolicyStyle(true);
  assert.equal(light.defaultWidthPx, NvStepperPolicy.stepperDefaultWidthPx);
  assert.equal(light.defaultHeightPx, NvStepperPolicy.stepperDefaultHeightPx);
  assert.equal(light.disabledOpacity, 0.5);
  assert.equal(dark.surfaceRgba, NvStepperPolicy.stepperSurfaceRgba[1]);

  assert.deepEqual(normalizeStepperBounds(10, 2), [2, 10]);
  assert.equal(clampStepperValue(15, 0, 10), 10);

  let v = 0;
  for (let i = 0; i < 10; i++) {
    const next = stepStepperValue(v, 0, 1, 0.1, true, 1);
    assert.ok(next !== null);
    v = next;
  }
  assert.equal(v, 1);
  assert.equal(stepStepperValue(v, 0, 1, 0.1, true, 1), 0);

  assert.equal(canDecrementStepper(0, 0, 10, false, false), false);
  assert.equal(canIncrementStepper(0, 0, 10, false, false), true);
  assert.equal(encodeStepperValue(-0), encodeStepperValue(0));
  assert.equal(decodeStepperValue(encodeStepperValue(2.5)), 2.5);
  assert.equal(decodeStepperValue(0x7fc0_0000), null);

  // step > max - min (0..=10, step=20, wraps=true).
  assert.equal(stepStepperValue(0, 0, 10, 20, true, 1), 10);
  assert.equal(stepStepperValue(10, 0, 10, 20, true, 1), 0);
  assert.equal(stepStepperValue(0, 0, 10, 20, true, -1), 10);
  assert.equal(stepStepperValue(10, 0, 10, 20, true, -1), 0);

  // NaN / +-inf bounds, steps, deltaSteps, and f32-overflowing/underflowing f64 inputs (1e39, 1e-46).
  assert.deepEqual(normalizeStepperBounds(Number.NaN, 10), [0, 0]);
  assert.deepEqual(normalizeStepperBounds(0, 1e39), [0, 0]);
  assert.equal(normalizeStepperStep(Number.NaN), 1);
  assert.equal(normalizeStepperStep(Number.POSITIVE_INFINITY), 1);
  assert.equal(normalizeStepperStep(1e39), 1);
  assert.equal(normalizeStepperStep(1e-46), 1);
  assert.equal(clampStepperValue(1e39, 2, 10), 2);
  assert.equal(stepStepperValue(5, 0, 10, 1e-46, false, 1), 6);
  assert.equal(stepStepperValue(5, 0, 1e39, 1, true, 1), null);
  assert.equal(stepStepperValue(5, 0, 10, 1, false, Number.NaN), null);
  assert.equal(stepStepperValue(5, 0, 10, 1, false, Number.POSITIVE_INFINITY), null);
  assert.equal(stepStepperValue(5, 0, 10, 1, false, Number.NEGATIVE_INFINITY), null);
  assert.equal(stepStepperValue(5, 0, 10, 1, false, 0.5), null);
  assert.equal(stepStepperValue(5, 0, 10, 1, false, 1.9), 6);
});
