import assert from 'node:assert/strict';
import test from 'node:test';

import {
  NV_PARTICLES_TAG,
  NvEmissionMode,
  NvParticleShape,
  NvParticlesPolicy,
  ParticlePool,
  ParticlesPlayer,
  applyNvParticlesProps,
  coinBurstProps,
  confettiProps,
  createReactNvParticles,
  nvParticlesDomProps,
  presetProps,
  sparklesProps,
  syncNvParticlesElement,
  type NvParticlesElement,
} from '../index.ts';

test('generated policy constants and preset factories match single-source bounds', () => {
  assert.equal(NvParticlesPolicy.particlesMaxPoolCapacity, 512);
  assert.equal(NvParticlesPolicy.particlesReducedMotionMaxCount, 24);

  const confetti = confettiProps({ burstSeq: 1 });
  assert.equal(confetti.shape, NvParticleShape.CONFETTI);
  assert.equal(confetti.count, 72);
  assert.equal(confetti.palette[0], NvParticlesPolicy.particlesConfettiPaletteRgba[0]);

  const sparkles = sparklesProps({ burstSeq: 1 });
  assert.equal(sparkles.shape, NvParticleShape.SPARKLE);
  assert.equal(sparkles.palette[0], NvParticlesPolicy.particlesSparklePaletteRgba[0]);

  const coins = coinBurstProps({ burstSeq: 2 });
  assert.equal(coins.shape, NvParticleShape.CIRCLE);
  assert.equal(coins.palette[0], NvParticlesPolicy.particlesCoinPaletteRgba[0]);
});

test('ParticlePool is deterministic and returns to 0 Hz idle after burst expiry', () => {
  const props = confettiProps({ burstSeq: 1, count: 64, lifetimeMs: 400 });
  const a = new ParticlePool(7);
  const b = new ParticlePool(7);

  assert.equal(a.isActive, false);
  assert.equal(a.syncConfig(props, 320, 240), true);
  assert.equal(b.syncConfig(props, 320, 240), true);
  assert.equal(a.activeCount, 64);
  assert.equal(a.isActive, true);

  for (let i = 0; i < 8; i++) {
    a.step(props, 1 / 60, 320, 240);
    b.step(props, 1 / 60, 320, 240);
  }
  assert.equal(a.activeCount, b.activeCount);
  assert.equal(a.x[0], b.x[0]);
  assert.equal(a.y[0], b.y[0]);

  for (let i = 0; i < 60; i++) {
    a.step(props, 1 / 60, 320, 240);
  }
  assert.equal(a.activeCount, 0);
  assert.equal(a.isActive, false);
});

test('reduced motion caps burst count and emits stationary sparkles', () => {
  const props = presetProps('confetti', { burstSeq: 1, count: 120, reducedMotion: true });
  const pool = new ParticlePool(1);
  pool.syncConfig(props, 300, 200);

  assert.equal(pool.activeCount, NvParticlesPolicy.particlesReducedMotionMaxCount);
  assert.equal(pool.shape[0], NvParticleShape.SPARKLE);
  const x0 = pool.x[0];
  const y0 = pool.y[0];
  pool.step(props, 0.016, 300, 200);
  assert.equal(pool.x[0], x0);
  assert.equal(pool.y[0], y0);
});

test('ParticlesPlayer fires onBurstComplete and reaches 0 Hz idle', () => {
  let completed = 0;
  const player = new ParticlesPlayer({
    props: confettiProps({ count: 32, lifetimeMs: 300 }),
    width: 320,
    height: 240,
    autoSchedule: false,
    onBurstComplete: () => {
      completed += 1;
    },
  });

  assert.equal(player.isActive, false);
  assert.equal(player.fireBurst(), 1);
  assert.equal(player.isActive, true);
  assert.equal(player.activeCount, 32);

  let active = true;
  for (let i = 0; i < 50; i++) {
    active = player.step(1 / 60);
    if (!active) break;
  }
  assert.equal(active, false);
  assert.equal(player.isActive, false);
  assert.equal(player.activeCount, 0);
  assert.equal(completed, 1);

  // Stream mode keeps active until switched back to burst.
  player.setProps(sparklesProps({ mode: NvEmissionMode.STREAM, birthRate: 20, lifetimeMs: 250 }));
  assert.equal(player.isActive, true);
  player.dispose();
});

test('createReactNvParticles and imperative sync helpers drive <nv-particles> props and events', () => {
  const captured: { tag: string; props: Record<string, unknown> | null } = { tag: '', props: null };
  const listeners = new Map<string, Set<() => void>>();
  let assignedProps: unknown = null;
  const fakeEl = {
    set props(v: unknown) {
      assignedProps = v;
    },
    addEventListener(type: string, fn: () => void) {
      let set = listeners.get(type);
      if (!set) {
        set = new Set();
        listeners.set(type, set);
      }
      set.add(fn);
    },
    removeEventListener(type: string, fn: () => void) {
      listeners.get(type)?.delete(fn);
    },
  } as unknown as NvParticlesElement;

  const cleanups: Array<() => void> = [];
  const NvParticles = createReactNvParticles({
    createElement(type, props) {
      captured.tag = type;
      captured.props = props;
      return { type, props };
    },
    useEffect(effect) {
      const cleanup = effect();
      if (typeof cleanup === 'function') cleanups.push(cleanup);
    },
    useRef<T>() {
      return { current: fakeEl as unknown as T };
    },
  });

  assert.equal(NvParticles.name, 'NvParticles');

  let bursts = 0;
  const custom = confettiProps({ count: 12 });
  NvParticles({
    preset: 'coinBurst',
    props: custom,
    burstSeq: 4,
    reducedMotion: true,
    clipToBounds: true,
    onBurstComplete: () => {
      bursts += 1;
    },
  });

  assert.equal(captured.tag, NV_PARTICLES_TAG);
  assert.equal(captured.props?.preset, 'coinBurst');
  assert.equal(captured.props?.['burst-seq'], '4');
  assert.equal(captured.props?.['reduced-motion'], '');
  assert.equal(captured.props?.['clip-to-bounds'], '');
  assert.deepEqual(assignedProps, { ...custom, burstSeq: 4 });

  for (const fn of listeners.get('nv-burst-complete') ?? []) fn();
  assert.equal(bursts, 1);

  for (const dispose of cleanups) dispose();
  assert.equal(listeners.get('nv-burst-complete')?.size ?? 0, 0);

  // Direct imperative API checks.
  assignedProps = null;
  applyNvParticlesProps(fakeEl, { props: custom });
  assert.equal(assignedProps, custom);

  const dispose = syncNvParticlesElement(fakeEl, {
    props: custom,
    burstSeq: 9,
    onBurstComplete: () => {
      bursts += 1;
    },
  });
  assert.deepEqual(assignedProps, { ...custom, burstSeq: 9 });
  for (const fn of listeners.get('nv-burst-complete') ?? []) fn();
  assert.equal(bursts, 2);
  dispose();
  assert.equal(listeners.get('nv-burst-complete')?.size ?? 0, 0);

  const dom = nvParticlesDomProps({ mode: 'stream', count: 16, paused: true });
  assert.equal(dom['mode'], 'stream');
  assert.equal(dom['count'], '16');
  assert.equal(dom['paused'], '');
});
