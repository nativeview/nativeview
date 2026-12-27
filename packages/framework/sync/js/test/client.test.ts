import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  RefusalReason,
  RoomAccess,
  RoomStatus,
  SyncAnchorBias,
  SyncClient,
  SyncMarkExpand,
  SyncMethods,
  decodeSyncValueWire,
  loadSyncWasm,
  type SyncDocChangedEvent,
  type SyncOutboundReadyEvent,
  type SyncPresenceChangedEvent,
  type SyncValue,
} from '../index.ts';

test('SyncClient.fromWasm + WasmServiceRouter run live CRDT, SyncValue tagged union, RAII handles, and push event fan-out/unsubscribe/stress', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_SYNC_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_sync.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath}); run cargo xtask module build sync --target wasm32-unknown-unknown`);
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadSyncWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = SyncClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      const alice = client.createRoom('design-review');
      const bob = client.createRoom('design-review');
      assert.equal(client.liveRoomCount(), 2);
      const aliceId = client.peerId(alice);
      assert.notEqual(aliceId, client.peerId(bob), 'every state has an id of its own');
      assert.equal(client.status(alice), RoomStatus.Offline);

      // 1. EXT-3 Push Events: fan-out to 2 concurrent docChanged subscribers + unsubscribe.
      const c1 = new AbortController();
      const c2 = new AbortController();
      const ev1: SyncDocChangedEvent[] = [];
      const ev2: SyncDocChangedEvent[] = [];
      const t1 = (async () => {
        for await (const e of client.docChanged(c1.signal)) {
          ev1.push(e);
          if (ev1.length >= 2) {
            c1.abort();
            break;
          }
        }
      })();
      const t2 = (async () => {
        for await (const e of client.docChanged(c2.signal)) {
          ev2.push(e);
          // Unsubscribe early after first event.
          c2.abort();
          break;
        }
      })();
      await Promise.resolve();

      // 2. EXT-5 SyncValue tagged union: all 7 variants round-trip losslessly.
      const variants: Array<[string, SyncValue]> = [
        ['v.null', { tag: 'Null' }],
        ['v.bool', { tag: 'Bool', value: true }],
        ['v.u32', { tag: 'Uint32', value: 42 }],
        ['v.u64', { tag: 'Uint64', value: 9_000_000_000n }],
        ['v.i64', { tag: 'Int64', value: -12345n }],
        ['v.text', { tag: 'Text', value: 'Launch Plan' }],
        ['v.bytes', { tag: 'Bytes', value: new Uint8Array([0xde, 0xad, 0xbe, 0xef]) }],
      ];
      for (let i = 0; i < variants.length; i += 1) {
        const [k, v] = variants[i]!;
        const op = client.setLww(alice, k, v, 1_000n + BigInt(i));
        assert.equal(op.peerId, aliceId);
        assert.deepEqual(client.getLww(alice, k), v);
      }

      await Promise.all([t1, t2]);
      assert.equal(ev1.length, 2, 'subscriber 1 received 2 docChanged events');
      assert.equal(ev2.length, 1, 'subscriber 2 unsubscribed cleanly after 1 event');
      assert.equal(ev1[0]?.ev.changedKeys[0], 'v.null');

      // 3. RGA list + PN-Counter + cross-peer snapshot convergence.
      const item1 = client.listPush(alice, 'tasks', { tag: 'Text', value: 'Ship SDK' });
      client.listPush(alice, 'tasks', { tag: 'Text', value: 'Write docs' });
      client.listDelete(alice, 'tasks', item1);
      const items = client.listRead(alice, 'tasks');
      assert.equal(items.length, 1);
      assert.deepEqual(items[0]?.value, { tag: 'Text', value: 'Write docs' });

      client.counterIncrement(alice, 'likes', 10n);
      client.counterDecrement(alice, 'likes', 3n);
      assert.equal(client.counterValue(alice, 'likes'), 7n);

      const snap = client.exportSnapshot(alice);
      client.ingestSyncFrame(bob, snap, 2_000n);
      assert.deepEqual(client.getLww(bob, 'v.text'), { tag: 'Text', value: 'Launch Plan' });
      assert.equal(client.counterValue(bob, 'likes'), 7n);

      // 3b. Collaborative text: edits, marks, range diffs, anchors, undo/redo, convergence.
      const rev1 = client.textEdit(
        alice,
        'notes.body',
        [{ tag: 'Insert', at: 0, text: 'hello world' }],
        false,
        2_100n,
      );
      assert.equal(client.textRead(alice, 'notes.body'), 'hello world');
      const anchor = client.textAnchor(alice, 'notes.body', 6, SyncAnchorBias.After);
      client.textEdit(
        alice,
        'notes.body',
        [
          { tag: 'Insert', at: 0, text: 'say ' },
          {
            tag: 'Mark',
            start: 4,
            end: 9,
            kind: 1,
            expand: SyncMarkExpand.After,
            value: { tag: 'Bool', value: true },
          },
        ],
        false,
        2_110n,
      );
      assert.equal(client.textRead(alice, 'notes.body'), 'say hello world');
      const resolved = client.textResolveAnchor(alice, 'notes.body', anchor);
      assert.deepEqual(resolved, { offset: 10, gone: false });
      const marks = client.textMarks(alice, 'notes.body', 0, 15);
      assert.equal(marks.length, 1);
      assert.equal(marks[0]?.expand, SyncMarkExpand.After);
      const delta = client.textChangesSince(alice, 'notes.body', rev1);
      assert.ok(delta.changes.length >= 2);
      assert.equal(client.textCanUndo(alice), true);
      assert.equal(client.textUndo(alice, 2_120n), true);
      assert.equal(client.textRead(alice, 'notes.body'), 'hello world');
      assert.equal(client.textCanRedo(alice), true);
      assert.equal(client.textRedo(alice, 2_130n), true);
      assert.equal(client.textRead(alice, 'notes.body'), 'say hello world');
      client.ingestSyncFrame(bob, client.exportSnapshot(alice), 2_140n);
      assert.equal(client.textRead(bob, 'notes.body'), 'say hello world');

      // 4. Presence push events + burst stress (40 cursor updates).
      const pCtrl = new AbortController();
      const presenceEvents: SyncPresenceChangedEvent[] = [];
      const pTask = (async () => {
        for await (const e of client.presenceChanged(pCtrl.signal)) {
          presenceEvents.push(e);
          pCtrl.abort();
          break;
        }
      })();
      const outCtrl = new AbortController();
      const outboundEvents: SyncOutboundReadyEvent[] = [];
      const outTask = (async () => {
        for await (const e of client.outboundReady(outCtrl.signal)) {
          outboundEvents.push(e);
          if (outboundEvents.length >= 40) {
            outCtrl.abort();
            break;
          }
        }
      })();
      await Promise.resolve();

      const metaBytes = new TextEncoder().encode('alice');
      client.setPresenceMeta(alice, metaBytes);
      for (let i = 0; i < 40; i += 1) {
        client.setCursor(alice, 10 + i, 20 + i);
      }
      await outTask;
      assert.equal(outboundEvents.length, 40, 'stress burst delivered 40 outboundReady events');
      assert.equal(outboundEvents[0]?.isPresence, true);

      const frame = client.pollPresenceFrame(alice, 3_000n);
      assert.ok(frame !== null && frame.byteLength > 0);
      assert.equal(client.ingestPresenceFrame(bob, frame, 3_010n), 1);
      await pTask;
      assert.equal(presenceEvents.length, 1);
      assert.equal(presenceEvents[0]?.peers[0]?.peerId, aliceId);
      assert.deepEqual(presenceEvents[0]?.peers[0]?.meta, metaBytes);
      assert.equal(client.peers(bob).length, 1);

      // A refused join is reported. Header and refusal keep their layout in every version: the
      // header of the join with operation 7, no operation id, one id, reason, reserved, detail.
      client.connect(alice);
      assert.equal(client.status(alice), RoomStatus.Connecting);
      const refusal = new Uint8Array(38);
      refusal.set(client.popSyncOutbound(alice)!.subarray(0, 12));
      refusal[1] = 7;
      refusal[28] = 1;
      refusal[32] = 8;
      client.ingestSyncFrame(alice, refusal, 3_020n);
      assert.equal(client.status(alice), RoomStatus.Refused);
      assert.equal(client.refusal(alice)?.reason, RefusalReason.UnsupportedVersion);
      assert.equal(client.access(alice), RoomAccess.ReadWrite);

      // The room says that peer 2 is "Ann", with id "a": operation 8, then the update.
      assert.equal(client.person(alice, 2n), null);
      const people = new Uint8Array([
        ...refusal.subarray(0, 12),
        0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0,
        97, 3, 0, 0, 0, 65, 110, 110, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
      ]);
      people[1] = 8;
      client.ingestSyncFrame(alice, people, 3_030n);
      assert.deepEqual(client.person(alice, 2n), { id: 'a', name: 'Ann', image: null });

      assert.deepEqual(client.setAside(alice), []);
      assert.equal(client.offerSetAside(alice), false);

      // 5. EXT-4 RAII handle close, double-close, use-after-close, Symbol.dispose.
      alice.close();
      assert.throws(
        () => alice.close(),
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.NullHandle,
      );
      assert.throws(
        () => client.status(alice),
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.NullHandle,
      );
      const disposeSym =
        (Symbol as { readonly dispose?: symbol }).dispose ?? Symbol.for('Symbol.dispose');
      (bob as unknown as Record<symbol, () => void>)[disposeSym]!();
      assert.equal(client.liveRoomCount(), 0);
    }

    // 6. Malformed wire rejection.
    assert.throws(() => decodeSyncValueWire(new _nv.WireReader(new Uint8Array([0xff]))));
    assert.throws(() =>
      router.invokeSync(SyncClient.SERVICE_ID, SyncMethods.createRoom, new Uint8Array([0xff])),
    );
  } finally {
    loaded.dispose();
  }
});
