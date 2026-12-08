import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Key64 } from '@nativeview/host';
import {
  ColorPickerTable,
  NvColorPickerPolicy,
  colorAlpha,
  colorBlue,
  colorGreen,
  colorRed,
  decodeColorPayload,
  encodeColorPayload,
  formatHexRgb,
  formatHexRgba,
  formatPickerHex,
  normalizeColorAlpha,
  packColorRgba,
  parseHexColor,
  resolveColorPickerPolicyStyle,
} from '../index.ts';

test('ColorPicker table, policy, RGBA8888 payload, and hex codec', () => {
  assert.ok(ColorPickerTable.key.equals(Key64.of('nv.color_picker')));
  assert.equal(ColorPickerTable.events.CHANGE, 0);
  assert.equal(ColorPickerTable.events.COMMIT, 1);

  const light = resolveColorPickerPolicyStyle(false);
  const dark = resolveColorPickerPolicyStyle(true);
  assert.equal(light.defaultWidthPx, NvColorPickerPolicy.colorPickerDefaultWidthPx);
  assert.equal(light.defaultHeightPx, 32);
  assert.equal(light.disabledOpacity, 0.5);
  assert.equal(dark.surfaceRgba, NvColorPickerPolicy.colorPickerSurfaceRgba[1]);
  assert.equal(dark.checkerDarkRgba, NvColorPickerPolicy.colorPickerCheckerDarkRgba[1]);

  const sample = packColorRgba(0x0a, 0xbc, 0xef, 0x80);
  assert.equal(colorRed(sample), 0x0a);
  assert.equal(colorGreen(sample), 0xbc);
  assert.equal(colorBlue(sample), 0xef);
  assert.equal(colorAlpha(sample), 0x80);

  const opaque = packColorRgba(0x0a, 0xbc, 0xef, 0xff);
  assert.equal(normalizeColorAlpha(sample, false), opaque);
  assert.equal(normalizeColorAlpha(sample, true), sample);
  assert.equal(decodeColorPayload(encodeColorPayload(sample, false)), opaque);
  assert.equal(decodeColorPayload(encodeColorPayload(sample, true)), sample);

  assert.equal(formatHexRgb(sample), '#0abcef');
  assert.equal(formatHexRgba(sample), '#0abcef80');
  assert.equal(formatPickerHex(sample, false), '#0abcef');
  assert.equal(formatPickerHex(sample, true), '#0abcef80');
  assert.equal(formatPickerHex(opaque, true), '#0abcef');

  assert.equal(parseHexColor('#0abcef'), opaque);
  assert.equal(parseHexColor(' #0ABCEF80 '), sample);
  assert.equal(parseHexColor('#f0a'), packColorRgba(0xff, 0x00, 0xaa, 0xff));
  assert.equal(parseHexColor('#f0a8'), packColorRgba(0xff, 0x00, 0xaa, 0x88));
  assert.equal(parseHexColor('0abcef'), null);
  assert.equal(parseHexColor('#12345'), null);
  assert.equal(parseHexColor('#gggggg'), null);
  assert.equal(parseHexColor(''), null);
});
