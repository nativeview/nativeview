import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Key64 } from '@nativeview/host';
import {
  NV_MAX_TIME_SECONDS,
  NV_TIME_NONE,
  NV_TIME_PAYLOAD_NONE,
  NvTimePickerPolicy,
  TimePickerTable,
  clampTime,
  decodeTimePayload,
  encodeTimePayload,
  formatDisplayTime,
  formatIsoTime,
  normalizeStepSeconds,
  normalizeTimeBounds,
  packTime,
  parseIsoTime,
  resolveTimePickerPolicyStyle,
  showsSeconds,
  stepTimeSeconds,
  unpackTime,
} from '../index.ts';

test('TimePicker table, policy, wall-clock helpers, and formatting', () => {
  assert.ok(TimePickerTable.key.equals(Key64.of('nv.time_picker')));
  assert.equal(TimePickerTable.events.CHANGE, 0);

  const light = resolveTimePickerPolicyStyle(false);
  const dark = resolveTimePickerPolicyStyle(true);
  assert.equal(light.defaultWidthPx, NvTimePickerPolicy.timePickerDefaultWidthPx);
  assert.equal(light.defaultHeightPx, NvTimePickerPolicy.timePickerDefaultHeightPx);
  assert.equal(light.disabledOpacity, 0.5);
  assert.equal(dark.surfaceRgba, NvTimePickerPolicy.timePickerSurfaceRgba[1]);

  assert.equal(packTime(14, 30, 45), 52_245);
  assert.deepEqual(unpackTime(52_245), [14, 30, 45]);
  assert.equal(packTime(24, 0, 0), null);
  assert.equal(normalizeStepSeconds(0), 60);
  assert.equal(showsSeconds(60), false);
  assert.equal(showsSeconds(15), true);
  assert.deepEqual(normalizeTimeBounds(61_200, 32_400), [32_400, 61_200]);
  assert.equal(clampTime(0, 32_400, 61_200), 32_400);
  assert.equal(formatIsoTime(52_245, true), '14:30:45');
  assert.equal(parseIsoTime('14:30:45'), 52_245);
  assert.equal(formatDisplayTime(0, false, false), '12:00 AM');
  assert.equal(formatDisplayTime(52_245, false, true), '2:30:45 PM');
  assert.equal(formatDisplayTime(NV_MAX_TIME_SECONDS, true, true), '23:59:59');
  assert.equal(encodeTimePayload(NV_TIME_NONE), NV_TIME_PAYLOAD_NONE);
  assert.equal(decodeTimePayload(NV_TIME_PAYLOAD_NONE), NV_TIME_NONE);
  assert.equal(decodeTimePayload(90_000), null);

  // stepTimeSeconds: seeding from TIME_NONE, bounds, clamping, non-finite/zero delta, and saturation.
  assert.equal(stepTimeSeconds(NV_TIME_NONE, 32_400, 61_200, 60, 1), 32_400);
  assert.equal(stepTimeSeconds(NV_TIME_NONE, NV_TIME_NONE, NV_TIME_NONE, 60, 1), 0);
  assert.equal(stepTimeSeconds(32_400, 32_400, 61_200, 0, 1), 32_460);
  assert.equal(stepTimeSeconds(32_400, 32_400, 61_200, 60, -1), null);
  assert.equal(stepTimeSeconds(61_200, 32_400, 61_200, 60, 1), null);
  assert.equal(stepTimeSeconds(61_170, 32_400, 61_200, 60, 1), 61_200);
  assert.equal(stepTimeSeconds(52_200, NV_TIME_NONE, NV_TIME_NONE, 60, Number.NaN), null);
  assert.equal(stepTimeSeconds(52_200, NV_TIME_NONE, NV_TIME_NONE, 60, Number.POSITIVE_INFINITY), null);
  assert.equal(stepTimeSeconds(0, NV_TIME_NONE, NV_TIME_NONE, 0xffff_ffff, 0x7fff_ffff), NV_MAX_TIME_SECONDS);
  assert.equal(stepTimeSeconds(NV_MAX_TIME_SECONDS, NV_TIME_NONE, NV_TIME_NONE, 0xffff_ffff, -0x7fff_ffff), 0);
});
