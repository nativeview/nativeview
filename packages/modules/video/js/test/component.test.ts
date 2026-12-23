import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  createNvVideoComponent,
  defineNvVideoElement,
  NvVideoElement,
  VIDEO_BIND_EVENT,
  VIDEO_INITIAL_SRC_ATTR,
  VIDEO_SESSION_ATTR,
} from '../index.ts';

class FakeVideoElement {
  readonly attrs = new Map<string, string>();
  readonly style: Record<string, string> = {};
  controls = false;
  dispatchedEvents: string[] = [];

  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  getAttribute(name: string): string | null {
    return this.attrs.get(name) ?? null;
  }
  removeAttribute(name: string): void {
    this.attrs.delete(name);
  }
  dispatchEvent(ev: Event): boolean {
    this.dispatchedEvents.push(ev.type);
    return true;
  }
}

test('NvVideoElement mounts light-DOM <video>, syncs attrs/props, and dispatches bind events', () => {
  const createdVideos: FakeVideoElement[] = [];
  const prevDoc = globalThis.document;
  (globalThis as unknown as { document: unknown }).document = {
    createElement(tag: string) {
      assert.equal(tag, 'video');
      const v = new FakeVideoElement();
      createdVideos.push(v);
      return v;
    },
  };
  try {
    const el = new NvVideoElement();
    const appended: unknown[] = [];
    (el as unknown as { appendChild: (c: unknown) => unknown }).appendChild = (c) => {
      appended.push(c);
      return c;
    };

    el.connectedCallback();
    assert.equal(createdVideos.length, 1);
    assert.equal(appended.length, 1);
    const vid = createdVideos[0]!;
    assert.equal(vid.getAttribute('playsinline'), '');
    assert.equal(vid.getAttribute(VIDEO_SESSION_ATTR), '0');
    assert.equal(vid.style.objectFit, 'contain');
    assert.equal(vid.controls, true);
    assert.deepEqual(vid.dispatchedEvents, [VIDEO_BIND_EVENT]);

    el.attributeChangedCallback('session-id', null, '42');
    el.attributeChangedCallback('fit', null, 'cover');
    el.attributeChangedCallback('controls', null, 'false');
    el.attributeChangedCallback('poster-uri', null, 'https://cdn.example.com/p.jpg');
    el.attributeChangedCallback('initial-src', null, 'https://cdn.example.com/clip.mp4');

    assert.equal(el.sessionId, 42);
    assert.equal(el.fit, 'cover');
    assert.equal(el.controls, false);
    assert.equal(vid.getAttribute(VIDEO_SESSION_ATTR), '42');
    assert.equal(vid.style.objectFit, 'cover');
    assert.equal(vid.getAttribute('controls'), null);
    assert.equal(vid.getAttribute('poster'), 'https://cdn.example.com/p.jpg');
    assert.equal(vid.getAttribute(VIDEO_INITIAL_SRC_ATTR), 'https://cdn.example.com/clip.mp4');

    el.disconnectedCallback();
    assert.equal(vid.getAttribute(VIDEO_SESSION_ATTR), '0');
  } finally {
    (globalThis as unknown as { document: unknown }).document = prevDoc;
  }
});

test('createNvVideoComponent produces typed React element descriptors for <nv-video>', () => {
  assert.equal(defineNvVideoElement('nv-video'), NvVideoElement);
  const NvVideo = createNvVideoComponent((type, props, ...children) => ({
    type,
    props: { ...(props ?? {}), children },
  }));
  const el = NvVideo({
    sessionId: 7,
    fit: 'fill',
    controls: true,
    posterUri: 'https://cdn.example.com/p.jpg',
    className: 'player',
  });
  assert.equal(el.type, 'nv-video');
  assert.equal(el.props['session-id'], '7');
  assert.equal(el.props['fit'], 'fill');
  assert.equal(el.props['controls'], '');
  assert.equal(el.props['poster-uri'], 'https://cdn.example.com/p.jpg');
  assert.equal(el.props['className'], 'player');
});
