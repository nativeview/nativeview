import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  DeepLinkOriginKind,
  GuardRuleAction,
  NavigationAction,
  RouterClient,
  RouterMethods,
  loadRouterWasm,
  type DeepLinkConfig,
  type RoutePattern,
  type RouterRouteChangedEvent,
} from '../index.ts';

const PATTERNS: RoutePattern[] = [
  { name: 'home', pattern: '/', title: 'Home' },
  { name: 'login', pattern: '/login', title: 'Sign In' },
  { name: 'admin', pattern: '/admin/*section', title: 'Admin' },
  { name: 'issue', pattern: '/issues/:id', title: 'Issue' },
  { name: 'settings', pattern: '/settings', title: 'Settings' },
];

test('RouterClient.fromWasm + WasmServiceRouter execute live Rust router with declarative guards, deep links, NavPacket, retained replay, fan-out, and stress', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_ROUTER_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_router.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath}); run cargo xtask module build router --target wasm32-unknown-unknown`);
    return;
  }

  const routerBus = new _nv.WasmServiceRouter();
  const loaded = await loadRouterWasm(readFileSync(wasmPath), routerBus);
  const direct = loaded.client;
  const routed = RouterClient.fromTransport(routerBus);

  try {
    for (const client of [direct, routed]) {
      const r = client.createRouter(PATTERNS, '/');
      assert.equal(client.liveRouterCount(), 1);
      assert.equal(client.canGoBack(r), false);
      assert.equal(client.stackDepth(r), 1);

      // 1. Retained replay + fan-out to 2 subscribers + early unsubscribe.
      const c1 = new AbortController();
      const c2 = new AbortController();
      const ev1: RouterRouteChangedEvent[] = [];
      const ev2: RouterRouteChangedEvent[] = [];
      const t1 = (async () => {
        for await (const e of client.routeChanged(c1.signal)) {
          ev1.push(e);
          if (ev1.length >= 2) {
            c1.abort();
            break;
          }
        }
      })();
      const t2 = (async () => {
        for await (const e of client.routeChanged(c2.signal)) {
          ev2.push(e);
          c2.abort();
          break;
        }
      })();
      await Promise.resolve();

      const s1 = client.push(r, '/issues/42?tab=comments#top');
      assert.equal(s1.patternName, 'issue');
      assert.equal(s1.params[0]?.key, 'id');
      assert.equal(s1.params[0]?.value, '42');
      assert.equal(s1.query[0]?.value, 'comments');
      assert.equal(s1.fragment, 'top');
      assert.equal(s1.canGoBack, true);
      assert.equal(s1.depth, 2);

      await Promise.all([t1, t2]);
      assert.equal(ev1.length, 2, 'subscriber 1 received retained snapshot + push');
      assert.equal(ev2.length, 1, 'subscriber 2 unsubscribed cleanly after retained replay');

      // 2. EXT-6 declarative guard rules + non-mutating pre-check.
      client.setGuardRules(r, [
        {
          matchPattern: 'admin',
          matchPathPrefix: '',
          action: GuardRuleAction.Redirect,
          redirectUri: '/login',
        },
        {
          matchPattern: 'settings',
          matchPathPrefix: '',
          action: GuardRuleAction.Block,
          redirectUri: '',
        },
      ]);
      const checkAdmin = client.checkNavigation(r, '/admin/users');
      assert.equal(checkAdmin.decision, GuardRuleAction.Redirect);
      assert.equal(checkAdmin.resolvedUri, '/login');
      assert.equal(checkAdmin.redirectHops, 1);

      const checkSettings = client.checkNavigation(r, '/settings');
      assert.equal(checkSettings.decision, GuardRuleAction.Block);

      const redirected = client.push(r, '/admin/users');
      assert.equal(redirected.uri, '/login');
      assert.throws(
        () => client.push(r, '/settings'),
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.PermissionDenied,
      );

      // 3. Modals, go(delta), popToRoot, deep links, NavPacket.
      const modalOpen = client.openModal(r, '/login');
      assert.equal(modalOpen.activeModalUri, '/login');
      const modalClosed = client.dismissModal(r);
      assert.equal(modalClosed.activeModalUri, null);

      const back = client.go(r, -1);
      assert.equal(back.canGoForward, true);
      const fwd = client.go(r, 1);
      assert.equal(fwd.uri, '/login');

      const dlCfg: DeepLinkConfig = {
        schemes: ['nv'],
        schemeHosts: ['app'],
        universalHosts: ['app.example.com'],
        allowHttp: false,
        allowWebPaths: true,
        basePrefix: '/v1',
        requireBasePrefix: false,
      };
      const extracted = client.extractDeepLink(dlCfg, 'https://app.example.com/v1/issues/77?sort=asc');
      assert.equal(extracted.path, '/issues/77');
      assert.equal(extracted.origin, DeepLinkOriginKind.UniversalLink);
      const applied = client.applyDeepLink(r, dlCfg, 'nv://app/issues/88');
      assert.equal(applied.uri, '/issues/88');

      const pkt = {
        action: NavigationAction.Push,
        canGoBack: true,
        canGoForward: false,
        isModal: false,
        stackDepth: 3,
        activeTabIndex: 0,
        uri: '/issues/88',
        tabId: 'main',
      };
      const rawPkt = client.encodeNavPacket(pkt);
      assert.deepEqual(client.decodeNavPacket(rawPkt), pkt);

      // 4. Stress burst: 25 rapid replace transitions delivered over routeChanged.
      const burstCtrl = new AbortController();
      let burstCount = 0;
      const burstTask = (async () => {
        for await (const _e of client.routeChanged(burstCtrl.signal)) {
          burstCount += 1;
          if (burstCount >= 25) {
            burstCtrl.abort();
            break;
          }
        }
      })();
      await Promise.resolve();
      for (let i = 0; i < 25; i += 1) {
        client.replace(r, `/issues/${100 + i}`);
      }
      await burstTask;
      assert.ok(burstCount >= 25);

      const root = client.popToRoot(r);
      assert.equal(root.uri, '/');

      // 5. EXT-4 RAII handle close + double-close + use-after-close.
      r.close();
      assert.equal(client.liveRouterCount(), 0);
      assert.throws(
        () => r.close(),
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.NullHandle,
      );
      assert.throws(
        () => client.current(r),
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.NullHandle,
      );
    }

    assert.throws(() =>
      routerBus.invokeSync(RouterClient.SERVICE_ID, RouterMethods.decodeNavPacket, new Uint8Array([1, 2, 3])),
    );
  } finally {
    loaded.dispose();
  }
});
