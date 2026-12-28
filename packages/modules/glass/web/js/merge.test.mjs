import test from 'node:test';
import assert from 'node:assert/strict';
import { mask } from './merge.js';

test('zero spacing is a hard union and positive spacing softens only the alpha contour', () => {
  const shapes = [{ x: 0, y: 0, w: 40, h: 40, r: 20 }, { x: 44, y: 0, w: 40, h: 40, r: 20 }];
  const hard = decodeURIComponent(mask(shapes, 84, 40, 0));
  assert.equal(hard.match(/<rect /g).length, 2);
  assert.ok(!hard.includes('feGaussianBlur'));
  const soft = decodeURIComponent(mask(shapes, 84, 40, 24));
  assert.ok(soft.includes('feGaussianBlur'));
  assert.ok(soft.includes('feFuncA'));
  assert.ok(!soft.includes('NaN'));
});

test('negative and NaN spacing fall back to a hard union without NaN', () => {
  const shapes = [{ x: 10, y: 20, w: 50, h: 50, r: 25 }, { x: 66, y: 20, w: 50, h: 50, r: 25 }];
  for (const bad of [-8, Number.NaN]) {
    const out = decodeURIComponent(mask(shapes, 106, 50, bad, 10, 20));
    assert.ok(!out.includes('feGaussianBlur'));
    assert.ok(!out.includes('NaN'));
    assert.ok(out.includes('x="0" y="0"'));
    assert.ok(out.includes('x="56" y="0"'));
  }
});

test('sigma clamps to a quarter of the smallest shape dimension so thin pills never erode', () => {
  const shapes = [{ x: 0, y: 0, w: 80, h: 16, r: 8 }, { x: 84, y: 0, w: 80, h: 16, r: 8 }];
  const out = decodeURIComponent(mask(shapes, 164, 16, 120));
  assert.ok(out.includes('stdDeviation="4"'), `expected clamped sigma=4, got ${out}`);
});
