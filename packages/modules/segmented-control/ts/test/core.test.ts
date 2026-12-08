import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Key64 } from '@nativeview/host';
import {
  NV_MAX_SEGMENTS,
  NV_SEGMENT_NONE,
  NvSegmentedControlPolicy,
  SegmentedControlTable,
  decodeSegmentIndex,
  decodeSegmentedOptions,
  encodeSegmentIndex,
  encodeSegmentedOptions,
  resolveSegmentNavKey,
  resolveSegmentedControlPolicyStyle,
  segmentDisabledMask,
  segmentIndexFromNorm,
} from '../index.ts';

test('SegmentedControl table, policy, options codec, and RTL navigation', () => {
  assert.ok(SegmentedControlTable.key.equals(Key64.of('nv.segmented_control')));
  assert.ok(SegmentedControlTable.resourceKinds.options.equals(Key64.of('nv.res.segmented_options')));
  assert.equal(SegmentedControlTable.events.CHANGE, 0);

  const light = resolveSegmentedControlPolicyStyle(false);
  const dark = resolveSegmentedControlPolicyStyle(true);
  assert.equal(light.defaultHeightPx, NvSegmentedControlPolicy.segmentedControlDefaultHeightPx);
  assert.equal(light.minSegmentWidthPx, 64);
  assert.equal(light.disabledOpacity, 0.5);
  assert.equal(dark.trackRgba, NvSegmentedControlPolicy.segmentedControlTrackRgba[1]);
  assert.equal(dark.pillRgba, NvSegmentedControlPolicy.segmentedControlPillRgba[1]);

  assert.equal(encodeSegmentIndex(2), 2);
  assert.equal(encodeSegmentIndex(null), NV_SEGMENT_NONE);
  assert.equal(encodeSegmentIndex(-1), NV_SEGMENT_NONE);
  assert.equal(decodeSegmentIndex(2), 2);
  assert.equal(decodeSegmentIndex(NV_SEGMENT_NONE), null);

  const items = [
    { value: 'day', label: 'Day', disabled: false },
    { value: 'week', label: 'Week', disabled: true },
    { value: 'month', label: 'Μήνας', disabled: false },
  ] as const;
  const encoded = encodeSegmentedOptions(items);
  assert.ok(encoded !== null);

  // Decode from non-zero byteOffset subarray.
  const padded = new Uint8Array(encoded.byteLength + 5);
  padded.set(encoded, 3);
  const decoded = decodeSegmentedOptions(padded.subarray(3, 3 + encoded.byteLength));
  assert.deepEqual(decoded, items);
  assert.equal(segmentDisabledMask(decoded!), 1 << 1);

  // Reject malformed payloads.
  assert.equal(decodeSegmentedOptions(new Uint8Array(0)), null);
  assert.equal(decodeSegmentedOptions(new Uint8Array(3)), null);
  assert.equal(decodeSegmentedOptions(new Uint8Array(8)), null);
  const badFlags = encoded.slice();
  new DataView(badFlags.buffer).setUint32(4, 0x02, true);
  assert.equal(decodeSegmentedOptions(badFlags), null);
  const badPad = encoded.slice();
  badPad[15] = 0x55;
  assert.equal(decodeSegmentedOptions(badPad), null);
  const badUtf8 = encoded.slice();
  badUtf8[12] = 0xff;
  assert.equal(decodeSegmentedOptions(badUtf8), null);
  assert.equal(decodeSegmentedOptions(encoded.subarray(0, encoded.byteLength - 4)), null);
  const tooMany = Array.from({ length: NV_MAX_SEGMENTS + 1 }, (_, i) => ({
    value: `v${i}`,
    label: `L${i}`,
    disabled: false,
  }));
  assert.equal(encodeSegmentedOptions(tooMany), null);

  // Hit-testing & RTL keyboard navigation.
  assert.equal(segmentIndexFromNorm(0.0, 3, false), 0);
  assert.equal(segmentIndexFromNorm(0.0, 3, true), 2);
  assert.equal(segmentIndexFromNorm(Number.NaN, 3, false), null);
  assert.equal(resolveSegmentNavKey('ArrowRight', 0, 1 << 1, 3, false), 2);
  assert.equal(resolveSegmentNavKey('ArrowLeft', 0, 1 << 1, 3, true), 2);
  assert.equal(resolveSegmentNavKey('Home', 2, 1 << 0, 3, false), 1);
  assert.equal(resolveSegmentNavKey('End', 0, 1 << 2, 3, false), 1);
  assert.equal(resolveSegmentNavKey('ArrowRight', 0, 0b111, 3, false), null);
});
