import assert from 'node:assert/strict';
import test from 'node:test';

import {
  clampRasterDimension,
  createNvShader,
  encodeShaderFlags,
  evalShaderPresetRgba,
  isShaderRunning,
  NvShader,
  NvShaderElement,
  NvShaderPolicy,
  NvShaderPreset,
  renderShaderPresetRgba,
  validateGlslSource,
  validateSpirvWords,
  validateUniformMap,
  type ReactLike,
} from '../index.ts';

test('evalShaderPresetRgba and renderShaderPresetRgba evaluate all 5 presets + Custom', () => {
  const presets = [
    NvShaderPreset.MESH_GRADIENT,
    NvShaderPreset.AURORA_GLOW,
    NvShaderPreset.RIPPLE_WAVE,
    NvShaderPreset.NOISE_GRAIN,
    NvShaderPreset.CHROMATIC_GLASS,
  ];
  const buf = new Uint8ClampedArray(8 * 8 * 4);
  for (const preset of presets) {
    const px = evalShaderPresetRgba(preset, 0.5, 0.5, 0.5, { uSpeed: 1.5 });
    assert.equal(px[3], 255);
    assert.equal(renderShaderPresetRgba(preset, 8, 8, 0.5, buf), true);
    assert.equal(buf[3], 255);
  }
  const customFallback = evalShaderPresetRgba(NvShaderPreset.CUSTOM, 0.5, 0.5, 0.0);
  assert.deepEqual(customFallback, [15, 23, 42, 255]);
});

test('policy validation enforces single-source NvShaderPolicy limits', () => {
  assert.equal(clampRasterDimension(99999), NvShaderPolicy.maxShaderRasterDim);
  assert.equal(validateGlslSource('').ok, false);
  assert.equal(validateGlslSource('void main() {}').ok, true);
  assert.equal(validateUniformMap({ uSpeed: 1.0 }).ok, true);

  const validSpirv = new Uint32Array(NvShaderPolicy.shaderSpirvMinWords);
  validSpirv[0] = NvShaderPolicy.shaderSpirvMagic;
  assert.equal(validateSpirvWords(validSpirv).ok, true);

  const badSpirv = new Uint32Array(NvShaderPolicy.shaderSpirvMinWords);
  assert.equal(validateSpirvWords(badSpirv).ok, false);

  const runningFlags = encodeShaderFlags(true, true, false);
  assert.equal(isShaderRunning(runningFlags), true);
  const pausedFlags = encodeShaderFlags(true, true, true);
  assert.equal(isShaderRunning(pausedFlags), false);
});

test('NvShaderElement and React NvShader wrapper apply props cleanly at 0 Hz idle', () => {
  const el = new NvShaderElement();
  const fakeStyle: Record<string, string> = {};
  (el as unknown as { style: Record<string, string> }).style = fakeStyle;

  el.attributeChangedCallback('preset', null, 'aurora-glow');
  el.attributeChangedCallback('time-s', null, '1.25');
  el.attributeChangedCallback('corner-radius', null, '18');
  assert.equal(el.preset, NvShaderPreset.AURORA_GLOW);
  assert.equal(el.timeS, 1.25);
  assert.equal(el.isRunning, false);
  assert.equal(fakeStyle.borderRadius, '18px');

  const effects: Array<() => void | (() => void)> = [];
  const fakeReact: ReactLike<{ type: string; props: Record<string, unknown> | null }> = {
    createElement(type, props) {
      return { type, props };
    },
    useEffect(effect) {
      effects.push(effect);
    },
    useRef<T>(_initial: T) {
      return { current: el as unknown as T };
    },
  };

  const BoundShader = createNvShader(fakeReact);
  const rendered = BoundShader({
    preset: 'ripple-wave',
    timeS: 0.5,
    animate: true,
    paused: true,
    cornerRadius: 12,
    uniforms: { uSpeed: 2.0 },
  });
  assert.equal(rendered.type, 'nv-shader');
  for (const fn of effects) fn();
  assert.equal(el.preset, NvShaderPreset.RIPPLE_WAVE);
  assert.equal(el.isRunning, false);
  assert.equal(el.animating, true);
  assert.equal((el as { animate?: unknown }).animate, undefined, 'the element does not shadow Element.animate');

  const standalone = NvShader({ react: fakeReact, preset: 'noise-grain' }) as { type: string };
  assert.equal(standalone.type, 'nv-shader');
});
