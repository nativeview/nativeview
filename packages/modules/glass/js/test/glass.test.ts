import assert from 'node:assert/strict';
import test from 'node:test';

import {
  computeGlassStyles,
  createNvGlass,
  NvGlass,
  NvGlassElement,
  NvGlassOpticsPolicy,
  NvGlassPolicy,
  NvGlassVariant,
  resolveGlassOptics,
  sanitizeMergeSpacing,
  type ReactLike,
} from '../index.ts';

test('resolveGlassOptics matches single-source NvGlassOpticsPolicy across variants', () => {
  const regular = resolveGlassOptics('regular');
  assert.equal(regular.blurSigma, NvGlassOpticsPolicy.glassRegularBlurPx);
  assert.equal(regular.saturation, NvGlassOpticsPolicy.glassRegularSaturationPct / 100);
  assert.equal(regular.refraction, NvGlassOpticsPolicy.glassRegularRefractionPct / 100);
  assert.equal(regular.specular, NvGlassOpticsPolicy.glassRegularSpecularPct / 100);

  const clear = resolveGlassOptics('clear', -1, -1, false, 6);
  assert.equal(clear.blurSigma, 6);
  assert.equal(clear.saturation, NvGlassOpticsPolicy.glassClearSaturationPct / 100);

  const interactiveTinted = resolveGlassOptics('tinted', 0.8, 0.7, true);
  assert.equal(interactiveTinted.displacementPx, 0.8 * NvGlassOpticsPolicy.glassMaxDisplacementPx);
  assert.ok(interactiveTinted.specular > 0.7);

  const container = resolveGlassOptics(NvGlassVariant.CONTAINER);
  assert.equal(container.blurSigma, 0);
  assert.equal(container.specular, 0);

  assert.equal(sanitizeMergeSpacing(-10), NvGlassPolicy.glassDefaultMergeSpacingPx);
  assert.equal(sanitizeMergeSpacing(500), NvGlassPolicy.glassMaxMergeSpacingPx);
});

test('computeGlassStyles emits backdrop-filter, tint, and specular rim', () => {
  const styles = computeGlassStyles({
    variant: 'tinted',
    tint: 'rgba(56, 189, 248, 0.33)',
    cornerRadius: 20,
    interactive: true,
    opacity: 0.9,
  });
  assert.equal(styles.isContainer, false);
  assert.match(styles.backdropFilter, /blur\(16\.00px\)/);
  assert.match(styles.backdropFilter, /saturate\(1\.60\)/);
  assert.equal(styles.backgroundColor, 'rgba(56, 189, 248, 0.33)');
  assert.equal(styles.borderRadius, '20px');
  assert.notEqual(styles.boxShadow, 'none');
  assert.equal(styles.opacity, '0.9');

  const container = computeGlassStyles({ variant: 'container' });
  assert.equal(container.isContainer, true);
  assert.equal(container.backdropFilter, 'none');
  assert.equal(container.isolation, 'isolate');
});

test('NvGlassElement syncs attributes and properties onto Light-DOM style', () => {
  const el = new NvGlassElement();
  const fakeStyle: Record<string, string> = {};
  (el as unknown as { style: Record<string, string> }).style = fakeStyle;

  el.connectedCallback();
  assert.match(fakeStyle.backdropFilter, /blur\(12\.00px\)/);
  assert.equal(fakeStyle.webkitBackdropFilter, fakeStyle.backdropFilter);

  el.attributeChangedCallback('variant', null, 'clear');
  el.attributeChangedCallback('blur-radius', null, '8');
  el.attributeChangedCallback('corner-radius', null, '24');
  el.attributeChangedCallback('interactive', null, 'true');
  assert.equal(el.variant, NvGlassVariant.CLEAR);
  assert.equal(el.blurRadius, 8);
  assert.equal(el.cornerRadius, 24);
  assert.equal(el.interactive, true);
  assert.match(fakeStyle.backdropFilter, /blur\(8\.00px\)/);
  assert.equal(fakeStyle.borderRadius, '24px');
});

test('createNvGlass and NvGlass create <nv-glass> element and apply props', () => {
  const el = new NvGlassElement();
  const fakeStyle: Record<string, string> = {};
  (el as unknown as { style: Record<string, string> }).style = fakeStyle;

  const effects: Array<() => void | (() => void)> = [];
  const fakeReact: ReactLike<{ type: string; props: Record<string, unknown> | null; children: unknown[] }> = {
    createElement(type, props, ...children) {
      return { type, props, children };
    },
    useEffect(effect) {
      effects.push(effect);
    },
    useRef<T>(_initial: T) {
      return { current: el as unknown as T };
    },
  };

  const BoundGlass = createNvGlass(fakeReact);
  const rendered = BoundGlass({
    variant: 'tinted',
    tint: 'rgba(56, 189, 248, 0.35)',
    cornerRadius: 22,
    interactive: true,
    children: 'Hello',
  });
  assert.equal(rendered.type, 'nv-glass');
  assert.deepEqual(rendered.children, ['Hello']);
  for (const fn of effects) fn();
  assert.equal(el.variant, NvGlassVariant.TINTED);
  assert.equal(el.cornerRadius, 22);
  assert.equal(fakeStyle.backgroundColor, 'rgba(56, 189, 248, 0.35)');

  const standalone = NvGlass({ react: fakeReact, variant: 'clear', cornerRadius: 12 }) as { type: string };
  assert.equal(standalone.type, 'nv-glass');
});
