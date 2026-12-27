import {
  createHybridHostRuntime,
  encodeUtf8Strict,
  ModStatus,
  NvLocalEventHub,
  NvServiceRegistry,
  WireWriter,
  type HybridHostRuntime,
} from '@nativeview/host';
import {
  NotificationsClient,
  NotificationsEvents,
  encodeNotificationEventRecordWire,
  encodePushMessageRecordWire,
  encodePushRegistrationWire,
  type HybridNotificationsEvents,
  type NotificationsProvider,
} from '../web/ts/notifications_hybrid.generated.ts';
import { createNotificationsHost, registerNotificationsServiceWorker } from '../web/js/host.js';

export * from '../web/ts/notifications_hybrid.generated.ts';
/** The browser `NotificationsProvider` and Service Worker helper the Rust web leaf installs; JS embedders can call them too. */
export { createNotificationsHost, registerNotificationsServiceWorker };

const RETAINED_EVENT_FLAG = 1;

const NOOP_EVENTS: HybridNotificationsEvents = {
  clicked: () => ModStatus.Ok,
  dismissed: () => ModStatus.Ok,
  pushTokenChanged: () => ModStatus.Ok,
  pushReceived: () => ModStatus.Ok,
  livePushToken: () => ModStatus.Ok,
  livePushToStartToken: () => ModStatus.Ok,
};

interface DefaultBrowserNotifications {
  readonly host: NotificationsProvider;
  readonly hub: NvLocalEventHub;
}

let _defaultBrowserNotifications: DefaultBrowserNotifications | null = null;

function createWiredBrowserNotifications(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): DefaultBrowserNotifications {
  const hub = new NvLocalEventHub();
  const host = createNotificationsHost(
    {
      clicked: (event) => {
        const w = new WireWriter();
        encodeNotificationEventRecordWire(w, event);
        hub.emit(NotificationsClient.SERVICE_ID, NotificationsEvents.clicked, 0, w.toBytes());
        return ModStatus.Ok;
      },
      dismissed: (id) => {
        hub.emit(NotificationsClient.SERVICE_ID, NotificationsEvents.dismissed, 0, encodeUtf8Strict(id));
        return ModStatus.Ok;
      },
      pushTokenChanged: (registration) => {
        const w = new WireWriter();
        encodePushRegistrationWire(w, registration);
        hub.emit(
          NotificationsClient.SERVICE_ID,
          NotificationsEvents.pushTokenChanged,
          RETAINED_EVENT_FLAG,
          w.toBytes(),
        );
        return ModStatus.Ok;
      },
      pushReceived: (message) => {
        const w = new WireWriter();
        encodePushMessageRecordWire(w, message);
        hub.emit(NotificationsClient.SERVICE_ID, NotificationsEvents.pushReceived, 0, w.toBytes());
        return ModStatus.Ok;
      },
      livePushToken: (id, tokenHex) => {
        const w = new WireWriter();
        w.putStr(id);
        w.putStr(tokenHex);
        hub.emit(NotificationsClient.SERVICE_ID, NotificationsEvents.livePushToken, 0, w.toBytes());
        return ModStatus.Ok;
      },
      livePushToStartToken: (tokenHex) => {
        hub.emit(
          NotificationsClient.SERVICE_ID,
          NotificationsEvents.livePushToStartToken,
          RETAINED_EVENT_FLAG,
          encodeUtf8Strict(tokenHex),
        );
        return ModStatus.Ok;
      },
    },
    rt,
  );
  return { host, hub };
}

function ensureDefaultBrowserNotifications(): DefaultBrowserNotifications {
  if (!_defaultBrowserNotifications) {
    _defaultBrowserNotifications = createWiredBrowserNotifications();
  }
  return _defaultBrowserNotifications;
}

/** Registers the browser `NotificationsProvider` as the default in-process provider for `new NotificationsClient()`. */
export function registerBrowserNotificationsProvider(
  events?: HybridNotificationsEvents,
  rt: HybridHostRuntime = createHybridHostRuntime(),
): NotificationsProvider {
  if (events) {
    const provider = createNotificationsHost(events, rt);
    NvServiceRegistry.registerProvider(NotificationsClient.SERVICE_ID, provider);
    return provider;
  }
  const wired = createWiredBrowserNotifications(rt);
  NvServiceRegistry.registerProvider(NotificationsClient.SERVICE_ID, wired.host);
  NvServiceRegistry.registerEventTransport(NotificationsClient.SERVICE_ID, wired.hub);
  return wired.host;
}

/** Creates an in-process `NotificationsClient` backed by `createNotificationsHost` (zero FFI hop). */
export function createBrowserNotificationsClient(
  events: HybridNotificationsEvents = NOOP_EVENTS,
  rt: HybridHostRuntime = createHybridHostRuntime(),
): NotificationsClient {
  return NotificationsClient.fromProvider(createNotificationsHost(events, rt));
}

NvServiceRegistry.registerDefaultProviderFactory(
  NotificationsClient.SERVICE_ID,
  () => ensureDefaultBrowserNotifications().host,
);
NvServiceRegistry.registerDefaultEventTransportFactory(
  NotificationsClient.SERVICE_ID,
  () => ensureDefaultBrowserNotifications().hub,
);
