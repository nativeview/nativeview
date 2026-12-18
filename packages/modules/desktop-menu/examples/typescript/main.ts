import { NvServiceRegistry } from '@nativeview/host';
import {
  DesktopMenuClient,
  MenuItemKind,
  PredefinedMenuRole,
  type DesktopMenuCapabilities,
  type DesktopMenuProvider,
  type MenuItemPatch,
  type MenuItemSpec,
} from '../../js/web.ts';

class DemoDesktopMenuProvider implements DesktopMenuProvider {
  appMenu: MenuItemSpec[] = [];
  capabilities(): DesktopMenuCapabilities {
    return {
      hasAppMenuBar: true,
      hasWindowMenuBar: false,
      hasNativeContextMenu: true,
      hasSystemTray: true,
      hasTrayTitle: true,
      hasTrayAnchorRect: true,
      hasTraySplitClicks: true,
      reserved: 0,
    };
  }
  setAppMenu(items: MenuItemSpec[]): void { this.appMenu = [...items]; }
  setWindowMenu(): void {}
  updateItem(patch: MenuItemPatch): void {
    const idx = this.appMenu.findIndex((i) => i.id === patch.itemId);
    if (idx >= 0 && patch.enabled !== null) {
      this.appMenu[idx] = { ...this.appMenu[idx]!, enabled: patch.enabled };
    }
  }
  showContextMenu(): void {}
  setTrayIcon(): void {}
  updateTrayIcon(): void {}
  removeTrayIcon(): void {}
  getTrayAnchorRect(): null { return null; }
}

const provider = new DemoDesktopMenuProvider();
NvServiceRegistry.registerProvider(DesktopMenuClient.SERVICE_ID, provider);

// #region quickstart
const menu = new DesktopMenuClient();
const caps = menu.capabilities();
if (caps.hasAppMenuBar) {
  menu.setAppMenu([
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
      enabled: false,
      checked: false,
      radioGroup: 0,
    },
  ]);
  menu.updateItem({ itemId: 10, label: null, enabled: true, checked: null });
}
// #endregion quickstart

if (provider.appMenu.length !== 2 || !provider.appMenu[1]!.enabled) {
  throw new Error('expected enabled Save item');
}
NvServiceRegistry.clear();
console.log('TypeScript DesktopMenuClient example passed');
