import assert from 'node:assert/strict';
import test from 'node:test';

import {
  NvCanvasElement,
  NvDrawListOpcode,
  applyNvCanvasProps,
  createNvCanvas,
  paintDrawList2D,
} from '../index.ts';

function encodeSampleDrawList(): Uint8Array {
  const words = new Uint32Array(7);
  const view = new DataView(words.buffer);
  view.setUint32(0, 1, true);
  view.setUint32(4, NvDrawListOpcode.FillRect, true);
  view.setFloat32(8, 4, true);
  view.setFloat32(12, 4, true);
  view.setFloat32(16, 40, true);
  view.setFloat32(20, 20, true);
  view.setUint32(24, 0xff38bdf8, true);
  return new Uint8Array(words.buffer);
}

test('paintDrawList2D validates and replays ops onto a Canvas2D-compatible context', () => {
  const calls: string[] = [];
  const fakeCtx = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    lineCap: 'butt',
    lineJoin: 'miter',
    globalCompositeOperation: 'source-over',
    save: () => calls.push('save'),
    restore: () => calls.push('restore'),
    beginPath: () => calls.push('beginPath'),
    rect: (x: number, y: number, w: number, h: number) => calls.push(`rect:${x},${y},${w},${h}`),
    clip: () => calls.push('clip'),
    fillRect: (x: number, y: number, w: number, h: number) => calls.push(`fillRect:${x},${y},${w},${h}`),
    clearRect: () => calls.push('clearRect'),
    arc: () => calls.push('arc'),
    arcTo: () => calls.push('arcTo'),
    moveTo: () => calls.push('moveTo'),
    lineTo: () => calls.push('lineTo'),
    closePath: () => calls.push('closePath'),
    fill: () => calls.push('fill'),
    stroke: () => calls.push('stroke'),
  } as unknown as CanvasRenderingContext2D;

  const bytes = encodeSampleDrawList();
  const err = paintDrawList2D(fakeCtx, 64, 32, bytes);
  assert.equal(err, null);
  assert.ok(calls.includes('fillRect:4,4,40,20'));
});

test('NvCanvasElement and createNvCanvas React wrapper accept DrawList bytes without DOM', () => {
  const bytes = encodeSampleDrawList();
  const el = new NvCanvasElement();
  applyNvCanvasProps(el, { drawList: bytes });
  assert.equal(el.drawList, bytes);
  assert.equal(el.lastError, null);

  let effectFn: (() => void | (() => void)) | null = null;
  const fakeReact = {
    createElement(type: string, props: Record<string, unknown> | null) {
      return { type, props };
    },
    useEffect(fn: () => void | (() => void)) {
      effectFn = fn;
    },
    useRef<T>(initial: T) {
      return { current: initial };
    },
  };
  const NvCanvas = createNvCanvas(fakeReact);
  const vnode = NvCanvas({ drawList: bytes, id: 'sparkline' }) as {
    type: string;
    props: Record<string, unknown>;
  };
  assert.equal(vnode.type, 'nv-canvas');
  assert.equal(vnode.props['id'], 'sparkline');
  assert.ok(effectFn !== null);
});
