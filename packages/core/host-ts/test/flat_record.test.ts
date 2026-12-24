import assert from 'node:assert/strict';
import { test } from 'node:test';

import { BoxShadowsView, FilterListView, MaskImageView, VisualTable } from '../src/index.ts';
import { FLAT_RECORD_VECTORS } from './flat_record_vectors.generated.ts';

function hex(text: string): number[] {
  return Array.from({ length: text.length / 2 }, (_, i) => Number.parseInt(text.slice(i * 2, i * 2 + 2), 16));
}

/** `HEX` or `HEX+HEX*N` (the second part N times). */
function blob(text: string): Uint8Array {
  const [head, repeat] = text.split('+') as [string, string | undefined];
  const [unit, times] = (repeat ?? '*0').split('*') as [string, string];
  const start = hex(head);
  const part = hex(unit);
  const out = new Uint8Array(start.length + part.length * Number(times));
  out.set(start);
  for (let at = start.length; at < out.length; at += part.length) out.set(part, at);
  return out;
}

function words(text: string): number[] {
  const bytes = blob(text);
  const view = new DataView(bytes.buffer);
  return Array.from({ length: bytes.length / 4 }, (_, i) => view.getUint32(i * 4, true));
}

for (const record of FLAT_RECORD_VECTORS) {
  test(`${record.kind} reads like the Rust reader`, () => {
    assert.ok(record.vectors.length > 50);
    for (const line of record.vectors) {
      const [name, bytes, values] = line.split('|') as [string, string, string];
      const raw = blob(bytes);
      // In the middle of a larger, unaligned buffer.
      const buffer = new Uint8Array(raw.length + 5);
      buffer.set(raw, 1);
      const read = record.read(buffer.subarray(1, 1 + raw.length));
      assert.deepEqual(read, values === 'reject' ? null : words(values), name);
    }
  });
}

test('flat records carry the kinds their table columns expect', () => {
  assert.deepEqual(MaskImageView.KIND, VisualTable.resourceKinds.maskImage);
  assert.deepEqual(BoxShadowsView.KIND, VisualTable.resourceKinds.boxShadows);
  assert.deepEqual(FilterListView.KIND, VisualTable.resourceKinds.filter);
});

/** The little-endian record of `values`. */
function record(...values: number[]): Uint8Array {
  return new Uint8Array(Uint32Array.from(values).buffer);
}

const f32 = (v: number): number => new Uint32Array(Float32Array.of(v).buffer)[0]!;

test('only integers in range are indexes', () => {
  const mask = MaskImageView.decode(record(1, f32(90), 2, f32(0.25), 0x11, f32(0.75), 0x22));
  assert.ok(mask !== null);
  assert.deepEqual([mask.stopOffset(0), mask.stopOffset(1), mask.stopColor(1)], [0.25, 0.75, 0x22]);
  for (const i of [-1, 2, 0.5, 1.5, -0.5, 1e-9, Number.NaN, Infinity, -Infinity, 2 ** 32, 2 ** 53]) {
    assert.equal(mask.stopOffset(i), 0, `offset ${i}`);
    assert.equal(mask.stopColor(i), 0, `color ${i}`);
  }

  const shadows = BoxShadowsView.decode(record(1, f32(1), f32(2), f32(3), f32(4), 5, 1));
  assert.ok(shadows !== null && shadows.shadowInset(0));
  assert.deepEqual([shadows.shadowInset(0.5), shadows.shadowInset(-1), shadows.shadowInset(1)], [false, false, false]);

  const stage = [1, ...Array.from({ length: 20 }, (_, k) => f32(k + 1)), 7];
  const filter = FilterListView.decode(record(0, 2, 4, 0, ...stage, ...stage));
  assert.ok(filter !== null);
  assert.deepEqual([filter.stageF(0, 0), filter.stageF(1, 19), filter.stageColor(1)], [1, 20, 7]);
  for (const k of [-1, 20, 0.5, 18.5, Number.NaN, Infinity]) assert.equal(filter.stageF(0, k), 0, `value ${k}`);
  for (const i of [-1, 2, 0.5, Number.NaN]) assert.equal(filter.stageF(i, 0), 0, `stage ${i}`);
});
