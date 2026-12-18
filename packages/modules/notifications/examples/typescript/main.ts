import { DirectError, ModStatus, NvServiceRegistry } from '@nativeview/host';
import {
  LiveSurfaceKind,
  NotificationPermission,
  NotificationUrgency,
  NotificationsClient,
  PushTransportKind,
  type NotificationRequest,
  type NotificationsProvider,
} from '../../js/index.ts';

const deliveredIds: string[] = [];
const provider: NotificationsProvider = {
  capabilities: () => ({
    supportsScheduling: false,
    supportsRepeatingSchedule: false,
    supportsActionButtons: false,
    supportsInlineReply: false,
    supportsChannels: false,
    supportsAttachments: false,
    supportsAppBadge: false,
    supportsRemotePush: false,
    supportsSilentPush: false,
    supportsForegroundPolicy: false,
    maxActions: 0,
    maxAttachments: 0,
    pushTransport: PushTransportKind.None,
    liveSurface: LiveSurfaceKind.None,
    supportsSandboxedPortal: false,
    supportsLivePromoted: false,
    supportsLiveProgress: false,
    supportsLiveTimer: false,
    reserved0: 0,
    reserved1: 0,
  }),
  checkPermission: () => NotificationPermission.Granted,
  requestPermission: async () => NotificationPermission.Granted,
  scheduleOrShow: (req: NotificationRequest) => {
    deliveredIds.push(req.id);
  },
  cancelNotification: () => {},
  cancelAll: () => {},
  cancelAllPackage: () => {},
  listPending: () => [],
  listDelivered: () => [...deliveredIds],
  upsertChannel: () => {},
  deleteChannel: () => {},
  setBadgeCount: () => {},
  setForegroundPresentation: () => {},
  registerPush: async () => {
    throw new DirectError(ModStatus.Unsupported, 'unsupported');
  },
  unregisterPush: async () => {},
  currentPushRegistration: () => null,
  pollEvents: () => [],
  pollPushMessages: () => [],
};

NvServiceRegistry.registerProvider(NotificationsClient.SERVICE_ID, provider);

try {
  // #region quickstart
  const notifications = new NotificationsClient();
  const permission = await notifications.requestPermission();
  if (permission === NotificationPermission.Granted) {
    notifications.scheduleOrShow({
      id: 'sync-done',
      title: 'Sync complete',
      body: 'All files are up to date.',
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
  }
  const delivered = notifications.listDelivered();
  // #endregion quickstart

  if (delivered.length !== 1 || delivered[0] !== 'sync-done') {
    throw new Error(`unexpected delivered notifications: ${delivered.join(',')}`);
  }
  console.log(`TypeScript NotificationsClient example passed: ${delivered[0]}`);
} finally {
  NvServiceRegistry.clear();
}
