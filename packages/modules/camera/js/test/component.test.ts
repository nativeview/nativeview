import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  CAMERA_FIT_ATTR,
  CAMERA_MIRROR_ATTR,
  CAMERA_ORIENTATION_ATTR,
  CAMERA_PREVIEW_EVENT,
  CAMERA_SESSION_ATTR,
  createNvCameraPreviewComponent,
  defineNvCameraPreviewElement,
  NvCameraPreviewElement,
} from '../index.ts';

class FakeVideoElement {
  readonly attrs = new Map<string, string>();
  readonly style: Record<string, string> = {};
  muted = false;
  playsInline = false;
  dispatchedEvents: string[] = [];

  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  getAttribute(name: string): string | null {
    return this.attrs.get(name) ?? null;
  }
  dispatchEvent(ev: Event): boolean {
    this.dispatchedEvents.push(ev.type);
    return true;
  }
}

test('NvCameraPreviewElement mounts light-DOM <video> and dispatches nvcamerapreview', () => {
  const created: FakeVideoElement[] = [];
  const prevDoc = globalThis.document;
  (globalThis as unknown as { document: unknown }).document = {
    createElement(tag: string) {
      assert.equal(tag, 'video');
      const v = new FakeVideoElement();
      created.push(v);
      return v;
    },
  };
  try {
    const el = new NvCameraPreviewElement();
    (el as unknown as { appendChild: (c: unknown) => unknown }).appendChild = (c) => c;

    el.connectedCallback();
    assert.equal(created.length, 1);
    const vid = created[0]!;
    assert.equal(vid.getAttribute('data-nv-camera'), '1');
    assert.equal(vid.getAttribute(CAMERA_SESSION_ATTR), '0');
    assert.equal(vid.getAttribute(CAMERA_FIT_ATTR), 'cover');
    assert.equal(vid.getAttribute(CAMERA_MIRROR_ATTR), 'auto');
    assert.equal(vid.getAttribute(CAMERA_ORIENTATION_ATTR), 'auto');
    assert.deepEqual(vid.dispatchedEvents, [CAMERA_PREVIEW_EVENT]);

    el.attributeChangedCallback('session-id', null, '11');
    el.attributeChangedCallback('fit', null, 'contain');
    el.attributeChangedCallback('mirror', null, 'always');
    el.attributeChangedCallback('orientation', null, 'portrait');

    assert.equal(el.sessionId, 11);
    assert.equal(el.fit, 'contain');
    assert.equal(el.mirror, 'always');
    assert.equal(el.orientation, 'portrait');
    assert.equal(vid.getAttribute(CAMERA_SESSION_ATTR), '11');
    assert.equal(vid.style.objectFit, 'contain');
    assert.equal(vid.style.scale, '-1 1');

    el.disconnectedCallback();
    assert.equal(vid.getAttribute(CAMERA_SESSION_ATTR), '0');
  } finally {
    (globalThis as unknown as { document: unknown }).document = prevDoc;
  }
});

test('createNvCameraPreviewComponent produces typed React element descriptors', () => {
  assert.equal(defineNvCameraPreviewElement('nv-camera-preview'), NvCameraPreviewElement);
  const NvCameraPreview = createNvCameraPreviewComponent((type, props, ...children) => ({
    type,
    props: { ...(props ?? {}), children },
  }));
  const el = NvCameraPreview({
    sessionId: 3,
    fit: 'contain',
    mirror: 'never',
    orientation: 'landscape-left',
    className: 'viewfinder',
  });
  assert.equal(el.type, 'nv-camera-preview');
  assert.equal(el.props['session-id'], '3');
  assert.equal(el.props['fit'], 'contain');
  assert.equal(el.props['mirror'], 'never');
  assert.equal(el.props['orientation'], 'landscape-left');
  assert.equal(el.props['className'], 'viewfinder');
});
