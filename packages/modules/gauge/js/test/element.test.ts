import assert from 'node:assert/strict';
import test from 'node:test';

import {
  NvGaugeElement,
  NvGaugeStyle,
  applyNvGaugeProps,
  createNvGauge,
  gaugeStyleToken,
  isCapacityGaugeStyle,
  isCircularGaugeStyle,
  isLinearGaugeStyle,
  normalizeGaugeFraction,
  parseGaugeStyleInput,
} from '../index.ts';

test('normalizeGaugeFraction matches Rust edge cases', () => {
  assert.equal(normalizeGaugeFraction(50, 0, 100), 0.5);
  assert.equal(normalizeGaugeFraction(-10, 0, 100), 0);
  assert.equal(normalizeGaugeFraction(150, 0, 100), 1);
  assert.equal(normalizeGaugeFraction(0, -50, 50), 0.5);
  assert.equal(normalizeGaugeFraction(5, 10, 10), 0);
  assert.equal(normalizeGaugeFraction(5, 20, 10), 0);
  assert.equal(normalizeGaugeFraction(Number.NaN, 0, 1), 0);
  assert.equal(normalizeGaugeFraction(0.5, Number.NaN, 1), 0);
  assert.equal(normalizeGaugeFraction(Number.POSITIVE_INFINITY, 0, 1), 0);
  const negZero = normalizeGaugeFraction(-0, 0, 1);
  assert.equal(Object.is(negZero, 0), true);
});

test('style predicates and parser use generated NvGaugeStyle discriminants', () => {
  assert.equal(parseGaugeStyleInput('circular'), NvGaugeStyle.CIRCULAR);
  assert.equal(parseGaugeStyleInput('circular-capacity'), NvGaugeStyle.CIRCULAR_CAPACITY);
  assert.equal(parseGaugeStyleInput('linear'), NvGaugeStyle.LINEAR);
  assert.equal(parseGaugeStyleInput('linear-capacity'), NvGaugeStyle.LINEAR_CAPACITY);
  assert.equal(parseGaugeStyleInput(NvGaugeStyle.LINEAR_CAPACITY), NvGaugeStyle.LINEAR_CAPACITY);

  assert.equal(isCircularGaugeStyle(NvGaugeStyle.CIRCULAR), true);
  assert.equal(isCircularGaugeStyle(NvGaugeStyle.CIRCULAR_CAPACITY), true);
  assert.equal(isLinearGaugeStyle(NvGaugeStyle.LINEAR), true);
  assert.equal(isLinearGaugeStyle(NvGaugeStyle.LINEAR_CAPACITY), true);
  assert.equal(isCapacityGaugeStyle(NvGaugeStyle.CIRCULAR_CAPACITY), true);
  assert.equal(isCapacityGaugeStyle(NvGaugeStyle.LINEAR), false);
  assert.equal(gaugeStyleToken(NvGaugeStyle.LINEAR_CAPACITY), 'linear-capacity');
});

test('NvGaugeElement properties and React wrapper sync cleanly without DOM', () => {
  const el = new NvGaugeElement();
  applyNvGaugeProps(el, {
    value: 72,
    min: 0,
    max: 100,
    gaugeStyle: 'circular-capacity',
    label: 'Battery',
    valueText: '72%',
    tint: '#34c759',
  });
  assert.equal(el.value, 72);
  assert.equal(el.min, 0);
  assert.equal(el.max, 100);
  assert.equal(el.gaugeStyle, NvGaugeStyle.CIRCULAR_CAPACITY);
  assert.equal(el.label, 'Battery');
  assert.equal(el.valueText, '72%');
  assert.equal(el.tint, '#34c759');
  assert.ok(Math.abs(el.normalizedFraction - 0.72) < 1e-6);

  let effectFn: (() => void | (() => void)) | null = null;
  const created: { type: string; props: Record<string, unknown> | null }[] = [];
  const fakeReact = {
    createElement(type: string, props: Record<string, unknown> | null) {
      created.push({ type, props });
      return { type, props };
    },
    useEffect(fn: () => void | (() => void)) {
      effectFn = fn;
    },
    useRef<T>(initial: T) {
      return { current: initial };
    },
  };

  const NvGauge = createNvGauge(fakeReact);
  const vnode = NvGauge({
    value: 40,
    min: 0,
    max: 100,
    gaugeStyle: 'linear',
    label: 'CPU',
    valueText: '40%',
    id: 'cpu-gauge',
  }) as { type: string; props: Record<string, unknown> };

  assert.equal(vnode.type, 'nv-gauge');
  assert.equal(vnode.props['id'], 'cpu-gauge');
  assert.ok(effectFn !== null);
});
