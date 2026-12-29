import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  createNvCustomElementComponent,
  mapNvElementAttrs,
  type NvReactHostProps,
} from '../src/index.ts';

interface FakeProps extends NvReactHostProps<HTMLElement> {
  sessionId?: number;
  fit?: 'contain' | 'cover';
}

test('mapNvElementAttrs maps element-specific and defined React host props without leaks', () => {
  const refObj = { current: null as HTMLElement | null };
  const attrs = mapNvElementAttrs<FakeProps>(
    { sessionId: 9, className: 'stage', style: { width: 320 }, ref: refObj },
    (p, out) => {
      if (p.sessionId !== undefined) out['session-id'] = String(p.sessionId);
      if (p.fit !== undefined) out['fit'] = p.fit;
    },
  );
  assert.deepEqual(attrs, {
    'session-id': '9',
    className: 'stage',
    style: { width: 320 },
    ref: refObj,
  });
  assert.equal('fit' in attrs, false);
});

test('createNvCustomElementComponent defines tag once, preserves displayName, and forwards children', () => {
  const defined: string[] = [];
  const NvFake = createNvCustomElementComponent<FakeProps>(
    (type, props, ...children) => ({ type, props: { ...(props ?? {}), children } }),
    'nv-fake-el',
    'NvFake',
    (tag) => defined.push(tag),
    (p, out) => {
      if (p.sessionId !== undefined) out['session-id'] = String(p.sessionId);
      if (p.fit !== undefined) out['fit'] = p.fit;
    },
  );
  assert.deepEqual(defined, ['nv-fake-el']);
  assert.equal(NvFake.name, 'NvFake');

  const el = NvFake({ sessionId: 4, fit: 'cover', className: 'host', children: 'inner' });
  assert.equal(el.type, 'nv-fake-el');
  assert.equal(el.props['session-id'], '4');
  assert.equal(el.props['fit'], 'cover');
  assert.equal(el.props['className'], 'host');
  assert.deepEqual(el.props['children'], ['inner']);
});
