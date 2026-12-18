import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireReader,
  WireWriter,
  type NvRawHostEvent,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  BarEdge,
  DesktopMenuClient,
  DesktopMenuEvents,
  DesktopMenuMethods,
  MenuEventSource,
  MenuItemKind,
  PredefinedMenuRole,
  TrayTrigger,
  decodeTrayIconSpecWire,
  encodeDesktopMenuCapabilitiesWire,
  encodeTrayAnchorRectWire,
  type ContextMenuRequest,
  type DesktopMenuCapabilities,
  type DesktopMenuProvider,
  type MenuItemPatch,
  type MenuItemSpec,
  type TrayAnchorRect,
  type TrayIconPatch,
  type TrayIconSpec,
} from '../web.ts';

class MemoryDesktopMenuProvider implements DesktopMenuProvider {
  appMenu: MenuItemSpec[] = [];
  windowMenus = new Map<number, MenuItemSpec[]>();
  trays = new Map<number, TrayIconSpec>();
  lastContext: ContextMenuRequest | null = null;

  capabilities(): DesktopMenuCapabilities {
    return {
      hasAppMenuBar: true,
      hasWindowMenuBar: true,
      hasNativeContextMenu: true,
      hasSystemTray: true,
      hasTrayTitle: true,
      hasTrayAnchorRect: true,
      hasTraySplitClicks: true,
      reserved: 0,
    };
  }

  setAppMenu(items: MenuItemSpec[]): void {
    this.appMenu = [...items];
  }

  setWindowMenu(surfaceId: number, items: MenuItemSpec[]): void {
    this.windowMenus.set(surfaceId, [...items]);
  }

  updateItem(patch: MenuItemPatch): void {
    const idx = this.appMenu.findIndex((i) => i.id === patch.itemId);
    if (idx < 0) throw new DirectError(ModStatus.InvalidArg, 'unknown item');
    const cur = this.appMenu[idx]!;
    this.appMenu[idx] = {
      ...cur,
      label: patch.label ?? cur.label,
      enabled: patch.enabled ?? cur.enabled,
      checked: patch.checked ?? cur.checked,
    };
  }

  showContextMenu(req: ContextMenuRequest): void {
    this.lastContext = req;
  }

  setTrayIcon(spec: TrayIconSpec): void {
    this.trays.set(spec.trayId, spec);
  }

  updateTrayIcon(patch: TrayIconPatch): void {
    const cur = this.trays.get(patch.trayId);
    if (!cur) throw new DirectError(ModStatus.InvalidArg, 'unknown tray');
    this.trays.set(patch.trayId, {
      ...cur,
      title: patch.title ?? cur.title,
      tooltip: patch.tooltip ?? cur.tooltip,
      visible: patch.visible ?? cur.visible,
    });
  }

  removeTrayIcon(trayId: number): void {
    this.trays.delete(trayId);
  }

  getTrayAnchorRect(trayId: number): TrayAnchorRect | null {
    if (!this.trays.has(trayId)) return null;
    return {
      x: 1200,
      y: 0,
      width: 24,
      height: 24,
      scaleFactor: 2,
      displayId: 1,
      barEdge: BarEdge.Top,
      isExact: true,
      reserved0: 0,
      reserved1: 0,
    };
  }
}

interface SubQueue {
  buf: NvRawHostEvent[];
  waiters: Array<(v: IteratorResult<NvRawHostEvent>) => void>;
  closed: boolean;
}

class WireDesktopMenuTransport implements NvServiceTransport {
  readonly backend = new MemoryDesktopMenuProvider();
  private subs = new Set<SubQueue>();

  get subscriberCount(): number {
    return this.subs.size;
  }

  emit(eventId: number, payload: Uint8Array): void {
    const ev: NvRawHostEvent = {
      serviceId: DesktopMenuClient.SERVICE_ID,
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
    if (methodId === DesktopMenuMethods.capabilities) {
      encodeDesktopMenuCapabilitiesWire(w, this.backend.capabilities());
      return w.toBytes();
    }
    if (methodId === DesktopMenuMethods.setTrayIcon) {
      const r = new WireReader(request);
      const spec = decodeTrayIconSpecWire(r);
      r.requireEnd();
      this.backend.setTrayIcon(spec);
      return new Uint8Array(0);
    }
    if (methodId === DesktopMenuMethods.getTrayAnchorRect) {
      const r = new WireReader(request);
      const id = r.readU32();
      r.requireEnd();
      const rect = this.backend.getTrayAnchorRect(id);
      if (rect) {
        w.putBool(true);
        encodeTrayAnchorRectWire(w, rect);
      } else {
        w.putBool(false);
      }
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

test('DesktopMenuClient in-process and default registry', () => {
  NvServiceRegistry.clear();
  try {
    const provider = new MemoryDesktopMenuProvider();
    NvServiceRegistry.registerProvider(DesktopMenuClient.SERVICE_ID, provider);

    const client = new DesktopMenuClient();
    assert.equal(client.capabilities().hasAppMenuBar, true);
    assert.equal(client.capabilities().hasSystemTray, true);

    const items: MenuItemSpec[] = [
      {
        id: 1,
        parentId: 0,
        kind: MenuItemKind.Submenu,
        role: PredefinedMenuRole.None,
        label: 'File',
        accelerator: '',
        enabled: true,
        checked: false,
        radioGroup: 0,
      },
      {
        id: 10,
        parentId: 1,
        kind: MenuItemKind.Action,
        role: PredefinedMenuRole.None,
        label: 'Save',
        accelerator: 'CmdOrCtrl+S',
        enabled: true,
        checked: false,
        radioGroup: 0,
      },
    ];
    client.setAppMenu(items);
    client.setWindowMenu(1, items);
    client.updateItem({ itemId: 10, label: 'Save*', enabled: false, checked: null });
    assert.equal(provider.appMenu[1]!.label, 'Save*');
    assert.equal(provider.appMenu[1]!.enabled, false);

    client.showContextMenu({
      requestId: 7n,
      surfaceId: 1,
      x: 120,
      y: 48,
      items: [items[1]!],
    });
    assert.equal(provider.lastContext?.requestId, 7n);

    client.setTrayIcon({
      trayId: 1,
      title: 'NV',
      tooltip: 'NativeView',
      accessibleLabel: 'NativeView',
      iconFrames: [],
      isTemplate: true,
      visible: true,
      menuOnLeftClick: false,
      menuItems: [],
    });
    client.updateTrayIcon({ trayId: 1, title: 'NV (3)', tooltip: null, visible: null });
    assert.equal(provider.trays.get(1)?.title, 'NV (3)');
    assert.equal(client.getTrayAnchorRect(1)?.barEdge, BarEdge.Top);
    client.removeTrayIcon(1);
    assert.equal(client.getTrayAnchorRect(1), null);
  } finally {
    NvServiceRegistry.clear();
  }
});

test('DesktopMenuClient wire transport events: fan-out, abort, malformed', async () => {
  const tx = new WireDesktopMenuTransport();
  const client = DesktopMenuClient.fromTransport(tx);

  client.setTrayIcon({
    trayId: 2,
    title: 'Status',
    tooltip: '',
    accessibleLabel: 'Status',
    iconFrames: [],
    isTemplate: true,
    visible: true,
    menuOnLeftClick: false,
    menuItems: [],
  });
  assert.equal(client.getTrayAnchorRect(2)?.barEdge, BarEdge.Top);
  assert.equal(client.getTrayAnchorRect(99), null);

  const acA = new AbortController();
  const acB = new AbortController();
  const actionsA: number[] = [];
  const actionsB: number[] = [];
  const closedIds: bigint[] = [];
  const triggers: TrayTrigger[] = [];
  const avails: boolean[] = [];

  const pA = (async () => {
    for await (const ev of client.menuAction(acA.signal)) {
      actionsA.push(ev.itemId);
      if (actionsA.length === 2) break;
    }
  })();
  const pB = (async () => {
    for await (const ev of client.menuAction(acB.signal)) {
      actionsB.push(ev.itemId);
      if (actionsB.length === 1) break;
    }
  })();
  const pClosed = (async () => {
    for await (const ev of client.contextMenuClosed()) {
      closedIds.push(ev.requestId);
      break;
    }
  })();
  const pTray = (async () => {
    for await (const ev of client.trayActivated()) {
      triggers.push(ev.trigger);
      break;
    }
  })();
  const pAvail = (async () => {
    for await (const ev of client.trayAvailabilityChanged()) {
      avails.push(ev.available);
      break;
    }
  })();

  await Promise.resolve();
  assert.equal(tx.subscriberCount, 5);

  tx.emit(DesktopMenuEvents.menuAction, new Uint8Array([0xff]));

  const wAct1 = new WireWriter();
  wAct1.putU8(MenuEventSource.AppMenuBar);
  wAct1.putU32(1);
  wAct1.putU32(10);
  tx.emit(DesktopMenuEvents.menuAction, wAct1.toBytes());

  const wClosed = new WireWriter();
  wClosed.putU64(7n);
  tx.emit(DesktopMenuEvents.contextMenuClosed, wClosed.toBytes());

  const wTrig = new WireWriter();
  wTrig.putU32(2);
  wTrig.putU8(TrayTrigger.LeftClick);
  encodeTrayAnchorRectWire(wTrig, {
    x: 1200,
    y: 0,
    width: 24,
    height: 24,
    scaleFactor: 2,
    displayId: 1,
    barEdge: BarEdge.Top,
    isExact: true,
    reserved0: 0,
    reserved1: 0,
  });
  tx.emit(DesktopMenuEvents.trayActivated, wTrig.toBytes());

  const wAvail = new WireWriter();
  wAvail.putBool(true);
  tx.emit(DesktopMenuEvents.trayAvailabilityChanged, wAvail.toBytes());

  await Promise.all([pB, pClosed, pTray, pAvail]);

  const wAct2 = new WireWriter();
  wAct2.putU8(MenuEventSource.TrayMenu);
  wAct2.putU32(0);
  wAct2.putU32(11);
  tx.emit(DesktopMenuEvents.menuAction, wAct2.toBytes());

  await pA;
  assert.deepEqual(actionsA, [10, 11]);
  assert.deepEqual(actionsB, [10]);
  assert.deepEqual(closedIds, [7n]);
  assert.deepEqual(triggers, [TrayTrigger.LeftClick]);
  assert.deepEqual(avails, [true]);
  assert.equal(tx.subscriberCount, 0);
});
