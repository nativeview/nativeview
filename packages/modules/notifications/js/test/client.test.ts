import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireWriter,
  encodeUtf8Strict,
  type NvRawHostEvent,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  LiveSurfaceKind,
  NotificationEventKind,
  NotificationPermission,
  NotificationUrgency,
  NotificationsClient,
  NotificationsEvents,
  NotificationsMethods,
  PushTransportKind,
  encodeNotificationEventRecordWire,
  encodePushMessageRecordWire,
  encodePushRegistrationWire,
  type ForegroundPresentation,
  type NotificationChannelSpec,
  type NotificationEventRecord,
  type NotificationRequest,
  type NotificationsCapabilities,
  type NotificationsProvider,
  type PendingNotificationInfo,
  type PushMessageRecord,
  type PushRegisterConfig,
  type PushRegistration,
} from '../index.ts';

class MemoryNotificationsProvider implements NotificationsProvider {
  permission: NotificationPermission = NotificationPermission.NotDetermined;
  delivered: string[] = [];

  capabilities(): NotificationsCapabilities {
    return {
      supportsScheduling: true,
      supportsRepeatingSchedule: false,
      supportsActionButtons: true,
      supportsInlineReply: false,
      supportsChannels: true,
      supportsAttachments: false,
      supportsAppBadge: true,
      supportsRemotePush: false,
      supportsSilentPush: false,
      supportsForegroundPolicy: true,
      maxActions: 4,
      maxAttachments: 0,
      pushTransport: PushTransportKind.None,
      liveSurface: LiveSurfaceKind.None,
      supportsSandboxedPortal: false,
      supportsLivePromoted: false,
      supportsLiveProgress: false,
      supportsLiveTimer: false,
      reserved0: 0,
      reserved1: 0,
    };
  }

  checkPermission(): NotificationPermission {
    return this.permission;
  }

  requestPermission(): Promise<NotificationPermission> {
    this.permission = NotificationPermission.Granted;
    return Promise.resolve(this.permission);
  }

  scheduleOrShow(request: NotificationRequest): void {
    if (!request.id || !request.title) {
      throw new DirectError(ModStatus.InvalidArg, 'invalid request');
    }
    if (!this.delivered.includes(request.id)) this.delivered.push(request.id);
  }

  cancelNotification(id: string): void {
    this.delivered = this.delivered.filter((x) => x !== id);
  }
  cancelAll(): void {
    this.delivered = [];
  }
  cancelAllPackage(): void {
    this.delivered = [];
  }
  listPending(): PendingNotificationInfo[] {
    return [];
  }
  listDelivered(): string[] {
    return [...this.delivered];
  }
  upsertChannel(_channel: NotificationChannelSpec): void {}
  deleteChannel(_channelId: string): void {}
  setBadgeCount(_count: number | null): void {}
  setForegroundPresentation(_policy: ForegroundPresentation): void {}
  registerPush(_config: PushRegisterConfig): Promise<PushRegistration> {
    return Promise.reject(new DirectError(ModStatus.Unsupported, 'no push'));
  }
  unregisterPush(): Promise<void> {
    return Promise.resolve();
  }
  currentPushRegistration(): PushRegistration | null {
    return null;
  }
  pollEvents(): NotificationEventRecord[] {
    return [];
  }
  pollPushMessages(): PushMessageRecord[] {
    return [];
  }
}

class MockNotificationsTransport implements NvServiceTransport {
  private readonly subs = new Set<(ev: NvRawHostEvent) => void>();
  private readonly retained = new Map<number, Uint8Array>();

  invokeSync(serviceId: number, methodId: number, _request: Uint8Array): Uint8Array {
    if (serviceId !== NotificationsClient.SERVICE_ID) {
      throw new DirectError(ModStatus.Unsupported, 'wrong service');
    }
    if (methodId === NotificationsMethods.checkPermission) {
      return new Uint8Array([NotificationPermission.Granted]);
    }
    if (methodId === NotificationsMethods.cancelAll) return new Uint8Array(0);
    throw new DirectError(ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(_serviceId: number, methodId: number): Promise<Uint8Array> {
    if (methodId === NotificationsMethods.requestPermission) {
      return new Uint8Array([NotificationPermission.Granted]);
    }
    throw new DirectError(ModStatus.Unsupported, 'unknown async');
  }

  async *events(serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {
    if (serviceId !== NotificationsClient.SERVICE_ID) return;
    const queue: NvRawHostEvent[] = [];
    for (const [eid, payload] of this.retained.entries()) {
      queue.push({ serviceId, eventId: eid, flags: 1, payload });
    }
    let wake: (() => void) | null = null;
    const onEv = (ev: NvRawHostEvent) => {
      queue.push(ev);
      if (wake) {
        const fn = wake;
        wake = null;
        fn();
      }
    };
    this.subs.add(onEv);
    const onAbort = () => {
      if (wake) {
        const fn = wake;
        wake = null;
        fn();
      }
    };
    signal?.addEventListener('abort', onAbort, { once: true });
    try {
      while (!signal?.aborted) {
        if (queue.length > 0) {
          yield queue.shift()!;
        } else {
          await new Promise<void>((resolve) => {
            wake = resolve;
          });
        }
      }
    } finally {
      this.subs.delete(onEv);
      signal?.removeEventListener('abort', onAbort);
    }
  }

  emit(eventId: number, payload: Uint8Array, retained = false): void {
    if (retained) this.retained.set(eventId, payload);
    const ev: NvRawHostEvent = {
      serviceId: NotificationsClient.SERVICE_ID,
      eventId,
      flags: retained ? 1 : 0,
      payload,
    };
    for (const fn of [...this.subs]) fn(ev);
  }
}

test('NotificationsClient over registered in-process provider handles methods', async () => {
  const provider = new MemoryNotificationsProvider();
  NvServiceRegistry.registerProvider(NotificationsClient.SERVICE_ID, provider);
  try {
    const client = new NotificationsClient();
    assert.equal(client.capabilities().supportsChannels, true);
    assert.equal(client.checkPermission(), NotificationPermission.NotDetermined);
    assert.equal(await client.requestPermission(), NotificationPermission.Granted);

    client.scheduleOrShow({
      id: 'ts-1',
      title: 'Hello',
      body: 'World',
      subtitle: null,
      tag: null,
      channelId: null,
      urgency: NotificationUrgency.Normal,
      silent: false,
      badge: null,
      url: null,
      trigger: null,
      actions: [],
      attachments: [],
      data: [],
      live: null,
    });
    assert.deepEqual(client.listDelivered(), ['ts-1']);
    client.cancelNotification('ts-1');
    assert.deepEqual(client.listDelivered(), []);
  } finally {
    NvServiceRegistry.clear();
  }
});

test('NotificationsClient.fromTransport over MockNotificationsTransport covers all 6 events, fan-out, unsubscribe, retained, malformed, stress', async () => {
  const tx = new MockNotificationsTransport();
  const client = NotificationsClient.fromTransport(tx);
  assert.equal(client.checkPermission(), NotificationPermission.Granted);
  assert.equal(await client.requestPermission(), NotificationPermission.Granted);

  // Retained pushTokenChanged & livePushToStartToken emitted before subscribing.
  const wTok = new WireWriter();
  encodePushRegistrationWire(wTok, {
    transport: PushTransportKind.WebPush,
    token: 'https://push.example/sub/1',
    webPushP256dh: null,
    webPushAuth: null,
    sandbox: false,
  });
  tx.emit(NotificationsEvents.pushTokenChanged, wTok.toBytes(), true);
  tx.emit(NotificationsEvents.livePushToStartToken, encodeUtf8Strict('pts-ts-hex'), true);

  const acRet = new AbortController();
  for await (const ev of client.pushTokenChanged(acRet.signal)) {
    assert.equal(ev.registration.token, 'https://push.example/sub/1');
    acRet.abort();
  }
  const acPts = new AbortController();
  for await (const ev of client.livePushToStartToken(acPts.signal)) {
    assert.equal(ev.tokenHex, 'pts-ts-hex');
    acPts.abort();
  }

  // Fan-out + AbortSignal unsubscribe on dismissed.
  const ac1 = new AbortController();
  const ac2 = new AbortController();
  const d1: string[] = [];
  const d2: string[] = [];
  const p1 = (async () => {
    for await (const ev of client.dismissed(ac1.signal)) {
      d1.push(ev.id);
      if (d1.length === 1) ac1.abort();
    }
  })();
  const p2 = (async () => {
    for await (const ev of client.dismissed(ac2.signal)) {
      d2.push(ev.id);
      if (d2.length === 2) ac2.abort();
    }
  })();
  await Promise.resolve();
  tx.emit(NotificationsEvents.dismissed, encodeUtf8Strict('d-1'));
  await p1;
  tx.emit(NotificationsEvents.dismissed, encodeUtf8Strict('d-2'));
  await p2;
  assert.deepEqual(d1, ['d-1']);
  assert.deepEqual(d2, ['d-1', 'd-2']);

  // Malformed payload resilience + clicked, pushReceived, livePushToken.
  const acOther = new AbortController();
  const clickP = (async () => {
    for await (const ev of client.clicked(acOther.signal)) return ev.event.id;
    return null;
  })();
  const pushP = (async () => {
    for await (const ev of client.pushReceived(acOther.signal)) return ev.message.id;
    return null;
  })();
  const liveP = (async () => {
    for await (const ev of client.livePushToken(acOther.signal)) return `${ev.id}:${ev.tokenHex}`;
    return null;
  })();
  await Promise.resolve();

  tx.emit(NotificationsEvents.clicked, new Uint8Array([0xff, 0xfe, 0xfd]));
  const wClick = new WireWriter();
  encodeNotificationEventRecordWire(wClick, {
    kind: NotificationEventKind.Clicked,
    id: 'click-ok',
    actionId: null,
    actionIndex: null,
    replyText: null,
    url: null,
    data: [],
    isRemote: false,
    foreground: true,
  });
  tx.emit(NotificationsEvents.clicked, wClick.toBytes());

  const wPush = new WireWriter();
  encodePushMessageRecordWire(wPush, {
    id: 'push-1',
    title: 'Hi',
    body: null,
    url: null,
    silent: false,
    data: [],
    receivedUnixMs: 1n,
  });
  tx.emit(NotificationsEvents.pushReceived, wPush.toBytes());

  const wLive = new WireWriter();
  wLive.putStr('dl-1');
  wLive.putStr('cafe');
  tx.emit(NotificationsEvents.livePushToken, wLive.toBytes());

  assert.equal(await clickP, 'click-ok');
  assert.equal(await pushP, 'push-1');
  assert.equal(await liveP, 'dl-1:cafe');
  acOther.abort();

  // Stress: 200 rapid dismissed events in FIFO order.
  const acStress = new AbortController();
  const stressIds: string[] = [];
  const stressP = (async () => {
    for await (const ev of client.dismissed(acStress.signal)) {
      stressIds.push(ev.id);
      if (stressIds.length === 200) acStress.abort();
    }
  })();
  await Promise.resolve();
  for (let i = 0; i < 200; i += 1) {
    tx.emit(NotificationsEvents.dismissed, encodeUtf8Strict(`s-${i}`));
  }
  await stressP;
  assert.equal(stressIds.length, 200);
  assert.equal(stressIds[0], 's-0');
  assert.equal(stressIds[199], 's-199');
});
