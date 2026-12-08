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
});
