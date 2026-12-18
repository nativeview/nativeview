import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireWriter,
  decodeOptRawStr,
  encodeUtf8Strict,
  type NvRawHostEvent,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  LiveActivityDismissalPolicy,
  WidgetsHostClient,
  WidgetsHostEvents,
  WidgetsHostMethods,
  encodeLiveActivityCapabilitiesWire,
  type ActiveLiveActivityInfo,
  type ActiveWidgetInfo,
  type LiveActivityCapabilities,
  type LiveActivityEndRequest,
  type LiveActivityStartRequest,
  type LiveActivityUpdateRequest,
  type WidgetsHostProvider,
} from '../web.ts';

class MemoryWidgetsHostProvider implements WidgetsHostProvider {
  reloads: Array<string | null> = [];
  activities = new Map<string, ActiveLiveActivityInfo>();
  private nextId = 1;

  reloadTimelines(kind: string | null): void {
    this.reloads.push(kind);
  }

  activeWidgets(): ActiveWidgetInfo[] {
    return [{ kind: 'todos', family: 1, instanceId: 'todos:0', configId: 'work' }];
  }

  sharedContainerDir(): string {
    return '/tmp/nv-widgets-shared';
  }

  startLiveActivity(req: LiveActivityStartRequest): string {
    const id = `act-${this.nextId++}`;
    this.activities.set(id, {
      activityId: id,
      kind: req.kind,
      rev: req.rev,
      isPromoted: true,
    });
    return id;
  }

  updateLiveActivity(req: LiveActivityUpdateRequest): void {
    const cur = this.activities.get(req.activityId);
    if (!cur) throw new DirectError(ModStatus.InvalidArg, 'unknown');
    this.activities.set(req.activityId, { ...cur, rev: req.rev });
  }

  endLiveActivity(req: LiveActivityEndRequest): void {
    if (!this.activities.delete(req.activityId)) {
      throw new DirectError(ModStatus.InvalidArg, 'unknown');
    }
  }

  liveActivityCapabilities(): LiveActivityCapabilities {
    return {
      supported: true,
      enabled: true,
      promotedEnabled: true,
      supportsProgressStyle: true,
      supportsRemotePush: true,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
    };
  }

  activeLiveActivities(): ActiveLiveActivityInfo[] {
    return Array.from(this.activities.values());
  }
}

interface SubQueue {
  buf: NvRawHostEvent[];
  waiters: Array<(v: IteratorResult<NvRawHostEvent>) => void>;
  closed: boolean;
}

class WireWidgetsTransport implements NvServiceTransport {
  readonly backend = new MemoryWidgetsHostProvider();
  private subs = new Set<SubQueue>();

  get subscriberCount(): number {
    return this.subs.size;
  }

  emit(eventId: number, payload: Uint8Array): void {
    const ev: NvRawHostEvent = {
      serviceId: WidgetsHostClient.SERVICE_ID,
      eventId,
      flags: 0,
      payload,
    };
    for (const q of this.subs) {
      if (q.closed) continue;
      const w = q.waiters.shift();
      if (w) w({ value: ev, done: false });
      else q.buf.push(ev);
    }
  }

  invokeSync(_serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    const w = new WireWriter();
    if (methodId === WidgetsHostMethods.reloadTimelines) {
      this.backend.reloadTimelines(decodeOptRawStr(request));
      return new Uint8Array(0);
    }
    if (methodId === WidgetsHostMethods.sharedContainerDir) {
      return encodeUtf8Strict(this.backend.sharedContainerDir());
    }
    if (methodId === WidgetsHostMethods.liveActivityCapabilities) {
      encodeLiveActivityCapabilitiesWire(w, this.backend.liveActivityCapabilities());
      return w.toBytes();
    }
    throw new DirectError(ModStatus.Unsupported, 'unsupported');
  }

  async invokeAsync(): Promise<Uint8Array> {
    throw new DirectError(ModStatus.Unsupported, 'no async');
  }

  async *events(_serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {
    const q: SubQueue = { buf: [], waiters: [], closed: false };
    this.subs.add(q);
    const finish = () => {
      q.closed = true;
      this.subs.delete(q);
      while (q.waiters.length > 0) q.waiters.shift()!({ value: undefined, done: true });
    };
    if (signal?.aborted) {
      finish();
      return;
    }
    signal?.addEventListener('abort', finish, { once: true });
    try {
      while (!q.closed) {
        if (q.buf.length > 0) {
          yield q.buf.shift()!;
        } else {
          const next = await new Promise<IteratorResult<NvRawHostEvent>>((resolve) => {
            q.waiters.push(resolve);
          });
          if (next.done) break;
          yield next.value;
        }
      }
    } finally {
      signal?.removeEventListener('abort', finish);
      finish();
    }
  }
}

test('WidgetsHostClient in-process and default registry', () => {
  NvServiceRegistry.clear();
  try {
    const provider = new MemoryWidgetsHostProvider();
    NvServiceRegistry.registerProvider(WidgetsHostClient.SERVICE_ID, provider);

    const client = new WidgetsHostClient();
    client.reloadTimelines('todos');
    client.reloadTimelines(null);
    assert.deepEqual(provider.reloads, ['todos', null]);
    assert.equal(client.activeWidgets()[0]!.kind, 'todos');
    assert.equal(client.sharedContainerDir(), '/tmp/nv-widgets-shared');
    assert.equal(client.liveActivityCapabilities().supported, true);

    const aid = client.startLiveActivity({
      kind: 'celestial',
      instanceId: 'main',
      rev: 1n,
      stateBytes: new Uint8Array([1, 2, 3]),
      staleDateEpochS: null,
      relevanceScore: 90,
      summary: null,
    });
    assert.equal(aid, 'act-1');
    client.updateLiveActivity({
      activityId: aid,
      rev: 2n,
      stateBytes: new Uint8Array([4, 5]),
      staleDateEpochS: null,
      relevanceScore: 95,
      summary: null,
    });
    assert.equal(client.activeLiveActivities()[0]!.rev, 2n);
    client.endLiveActivity({
      activityId: aid,
      finalRev: 3n,
      finalStateBytes: new Uint8Array([6]),
      dismissalPolicy: LiveActivityDismissalPolicy.Immediate,
      dismissAfterEpochS: null,
      summary: null,
    });
    assert.equal(client.activeLiveActivities().length, 0);
  } finally {
    NvServiceRegistry.clear();
  }
});

test('WidgetsHostClient wire transport events: fan-out, abort, malformed', async () => {
  const tx = new WireWidgetsTransport();
  const client = WidgetsHostClient.fromTransport(tx);

  client.reloadTimelines('focus');
  assert.equal(client.sharedContainerDir(), '/tmp/nv-widgets-shared');
  assert.equal(client.liveActivityCapabilities().supported, true);

  let changedA = 0;
  let changedB = 0;
  const tokens: string[] = [];
  const pts: string[] = [];
  const actions: string[] = [];

  const pA = (async () => {
    for await (const _ of client.widgetsChanged()) {
      changedA += 1;
      if (changedA === 2) break;
    }
  })();
  const pB = (async () => {
    for await (const _ of client.widgetsChanged()) {
      changedB += 1;
      if (changedB === 1) break;
    }
  })();
  const pTok = (async () => {
    for await (const ev of client.liveActivityPushToken()) {
      tokens.push(ev.tokenHex);
      break;
    }
  })();
  const pPts = (async () => {
    for await (const ev of client.liveActivityPushToStartToken()) {
      pts.push(ev.tokenHex);
      break;
    }
  })();
  const pAct = (async () => {
    for await (const ev of client.liveActivityAction()) {
      actions.push(`${ev.actionId}@${ev.url ?? ''}`);
      break;
    }
  })();

  await Promise.resolve();
  assert.equal(tx.subscriberCount, 5);

  tx.emit(WidgetsHostEvents.widgetsChanged, new Uint8Array([1]));
  tx.emit(WidgetsHostEvents.liveActivityAction, new Uint8Array([0xff]));

  tx.emit(WidgetsHostEvents.widgetsChanged, new Uint8Array(0));
  const wTok = new WireWriter();
  wTok.putStr('act-1');
  wTok.putStr('deadbeef');
  tx.emit(WidgetsHostEvents.liveActivityPushToken, wTok.toBytes());
  tx.emit(WidgetsHostEvents.liveActivityPushToStartToken, encodeUtf8Strict('cafebabe'));
  const wAct = new WireWriter();
  wAct.putStr('act-1');
  wAct.putStr('toggle');
  wAct.putBool(true);
  wAct.putStr('nv://toggle');
  tx.emit(WidgetsHostEvents.liveActivityAction, wAct.toBytes());

  await Promise.all([pB, pTok, pPts, pAct]);
  tx.emit(WidgetsHostEvents.widgetsChanged, new Uint8Array(0));
  await pA;

  assert.equal(changedA, 2);
  assert.equal(changedB, 1);
  assert.deepEqual(tokens, ['deadbeef']);
  assert.deepEqual(pts, ['cafebabe']);
  assert.deepEqual(actions, ['toggle@nv://toggle']);
  assert.equal(tx.subscriberCount, 0);
});
