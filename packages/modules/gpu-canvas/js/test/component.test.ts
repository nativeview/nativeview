import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  createNvGpuCanvasComponent,
  defineNvGpuCanvasElement,
  GPU_FRAME_REV_ATTR,
  GPU_SURFACE_ATTR,
  GPU_SURFACE_ID_ATTR,
  NvGpuCanvasElement,
} from '../index.ts';

class FakeCanvasElement {
  readonly attrs = new Map<string, string>();
  readonly style: Record<string, string> = {};
  width = 0;
  height = 0;
  presented: Array<{ width: number; height: number }> = [];

  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  getAttribute(name: string): string | null {
    return this.attrs.get(name) ?? null;
  }
  getContext(kind: string) {
    assert.equal(kind, '2d');
    return {
      putImageData: (img: { width: number; height: number }) => {
        this.presented.push({ width: img.width, height: img.height });
      },
    };
  }
}

test('NvGpuCanvasElement mounts light-DOM <canvas>, syncs attrs, and presents RGBA frames', () => {
  const created: FakeCanvasElement[] = [];
  const prevDoc = globalThis.document;
  (globalThis as unknown as { document: unknown }).document = {
    createElement(tag: string) {
      assert.equal(tag, 'canvas');
      const c = new FakeCanvasElement();
      created.push(c);
      return c;
    },
  };
  try {
    const el = new NvGpuCanvasElement();
    (el as unknown as { appendChild: (c: unknown) => unknown }).appendChild = (c) => c;

    el.connectedCallback();
    assert.equal(created.length, 1);
    const canvas = created[0]!;
    assert.equal(canvas.getAttribute(GPU_SURFACE_ATTR), '1');
    assert.equal(canvas.getAttribute(GPU_SURFACE_ID_ATTR), '0');

    el.attributeChangedCallback('surface-id', null, '9');
    el.attributeChangedCallback('frame-rev', null, '2');
    el.attributeChangedCallback('width', null, '16');
    el.attributeChangedCallback('height', null, '8');

    assert.equal(el.surfaceId, 9);
    assert.equal(el.frameRev, 2);
    assert.equal(canvas.width, 16);
    assert.equal(canvas.height, 8);
    assert.equal(canvas.getAttribute(GPU_SURFACE_ID_ATTR), '9');
    assert.equal(canvas.getAttribute(GPU_FRAME_REV_ATTR), '2');

    const ok = el.presentRgba(2, 2, new Uint8ClampedArray(2 * 2 * 4));
    assert.equal(ok, true);
    assert.equal(el.frameRev, 3);
    assert.deepEqual(canvas.presented, [{ width: 2, height: 2 }]);

    el.disconnectedCallback();
    assert.equal(canvas.getAttribute(GPU_SURFACE_ID_ATTR), '0');
  } finally {
    (globalThis as unknown as { document: unknown }).document = prevDoc;
  }
});

test('createNvGpuCanvasComponent produces typed React element descriptors', () => {
  assert.equal(defineNvGpuCanvasElement('nv-gpu-canvas'), NvGpuCanvasElement);
  const NvGpuCanvas = createNvGpuCanvasComponent((type, props, ...children) => ({
    type,
    props: { ...(props ?? {}), children },
  }));
  const el = NvGpuCanvas({
    surfaceId: 12,
    frameRev: 4,
    width: 640,
    height: 480,
    className: 'viewport',
  });
  assert.equal(el.type, 'nv-gpu-canvas');
  assert.equal(el.props['surface-id'], '12');
  assert.equal(el.props['frame-rev'], '4');
  assert.equal(el.props['width'], '640');
  assert.equal(el.props['height'], '480');
  assert.equal(el.props['className'], 'viewport');
});
