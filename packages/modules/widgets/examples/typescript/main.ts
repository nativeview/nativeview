import { NvServiceRegistry } from '@nativeview/host';
import {
  WidgetsHostClient,
  type ActiveLiveActivityInfo,
  type ActiveWidgetInfo,
  type LiveActivityCapabilities,
  type WidgetsHostProvider,
} from '../../js/web.ts';

class DemoWidgetsHostProvider implements WidgetsHostProvider {
  reloads: Array<string | null> = [];
  reloadTimelines(kind: string | null): void { this.reloads.push(kind); }
  activeWidgets(): ActiveWidgetInfo[] {
    return [{ kind: 'todos', family: 1, instanceId: 'todos:0', configId: null }];
  }
  sharedContainerDir(): string { return '/tmp/nv-widgets-demo'; }
  startLiveActivity(): string { return 'act-1'; }
  updateLiveActivity(): void {}
  endLiveActivity(): void {}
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
  activeLiveActivities(): ActiveLiveActivityInfo[] { return []; }
}

const provider = new DemoWidgetsHostProvider();
NvServiceRegistry.registerProvider(WidgetsHostClient.SERVICE_ID, provider);

// #region quickstart
const widgets = new WidgetsHostClient();
const dir = widgets.sharedContainerDir();
widgets.reloadTimelines('todos');
const active = widgets.activeWidgets();
// #endregion quickstart

if (dir !== '/tmp/nv-widgets-demo' || active.length !== 1 || provider.reloads[0] !== 'todos') {
  throw new Error('unexpected widgets state');
}
NvServiceRegistry.clear();
console.log('TypeScript WidgetsHostClient example passed');
