import 'package:nativeview_desktop_menu_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

final class _DemoDesktopMenuLocal implements DesktopMenuLocalProvider {
  List<MenuItemSpec> appMenu = [];
  @override
  DesktopMenuCapabilities capabilities() => const DesktopMenuCapabilities(
        hasAppMenuBar: true,
        hasWindowMenuBar: false,
        hasNativeContextMenu: true,
        hasSystemTray: true,
        hasTrayTitle: true,
        hasTrayAnchorRect: true,
        hasTraySplitClicks: true,
        reserved: 0,
      );
  @override
  void setAppMenu(List<MenuItemSpec> items) => appMenu = List.of(items);
  @override
  void setWindowMenu(int surfaceId, List<MenuItemSpec> items) {}
  @override
  void updateItem(MenuItemPatch patch) {
    final idx = appMenu.indexWhere((i) => i.id == patch.itemId);
    if (idx >= 0 && patch.enabled != null) {
      final cur = appMenu[idx];
      appMenu[idx] = MenuItemSpec(
        id: cur.id,
        parentId: cur.parentId,
        kind: cur.kind,
        role: cur.role,
        label: cur.label,
        accelerator: cur.accelerator,
        enabled: patch.enabled!,
        checked: cur.checked,
        radioGroup: cur.radioGroup,
      );
    }
  }
  @override
  void showContextMenu(ContextMenuRequest req) {}
  @override
  void setTrayIcon(TrayIconSpec spec) {}
  @override
  void updateTrayIcon(TrayIconPatch patch) {}
  @override
  void removeTrayIcon(int trayId) {}
  @override
  TrayAnchorRect? getTrayAnchorRect(int trayId) => null;
}

void main() {
  final provider = _DemoDesktopMenuLocal();
  NvServiceRegistry.registerProvider(DesktopMenuDirectConstants.serviceId, provider);

  // #region quickstart
  final menu = DesktopMenuClient();
  final caps = menu.capabilities();
  if (caps.hasAppMenuBar) {
    menu.setAppMenu(const [
      MenuItemSpec(
        id: 1,
        parentId: 0,
        kind: MenuItemKind.submenu,
        role: PredefinedMenuRole.none,
        label: 'File',
        accelerator: '',
        enabled: true,
        checked: false,
        radioGroup: 0,
      ),
      MenuItemSpec(
        id: 10,
        parentId: 1,
        kind: MenuItemKind.action,
        role: PredefinedMenuRole.none,
        label: 'Save',
        accelerator: 'CmdOrCtrl+S',
        enabled: false,
        checked: false,
        radioGroup: 0,
      ),
    ]);
    menu.updateItem(const MenuItemPatch(itemId: 10, enabled: true));
  }
  // #endregion quickstart

  if (provider.appMenu.length != 2 || !provider.appMenu[1].enabled) {
    throw StateError('expected enabled Save item');
  }
  NvServiceRegistry.clear();
  print('Dart DesktopMenuClient example passed');
}
