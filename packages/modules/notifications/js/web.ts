import { createHybridHostRuntime, ModStatus, NvServiceRegistry, type HybridHostRuntime } from '@nativeview/host';
import {
  NotificationsClient,
  type HybridNotificationsEvents,
  type NotificationsProvider,
} from '../web/ts/notifications_hybrid.generated.ts';
import { createNotificationsHost } from '../web/js/host.js';

export * from '../web/ts/notifications_hybrid.generated.ts';
/** The browser `NotificationsProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createNotificationsHost };

const NOOP_EVENTS: HybridNotificationsEvents = {
  clicked: () => ModStatus.Ok,
  dismissed: () => ModStatus.Ok,
  pushTokenChanged: () => ModStatus.Ok,
  pushReceived: () => ModStatus.Ok,
  livePushToken: () => ModStatus.Ok,
  livePushToStartToken: () => ModStatus.Ok,
};

/** Registers the browser `NotificationsProvider` as the default in-process provider for `new NotificationsClient()`. */
export function registerBrowserNotificationsProvider(
  events: HybridNotificationsEvents = NOOP_EVENTS,
  rt: HybridHostRuntime = createHybridHostRuntime(),
): NotificationsProvider {
  const provider = createNotificationsHost(events, rt);
  NvServiceRegistry.registerProvider(NotificationsClient.SERVICE_ID, provider);
  return provider;
}

/** Creates an in-process `NotificationsClient` backed by `createNotificationsHost` (zero FFI hop). */
export function createBrowserNotificationsClient(
  events: HybridNotificationsEvents = NOOP_EVENTS,
  rt: HybridHostRuntime = createHybridHostRuntime(),
): NotificationsClient {
  return NotificationsClient.fromProvider(createNotificationsHost(events, rt));
}
