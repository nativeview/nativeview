import CNvAbi
import Foundation
import NativeViewDesktopMenuApple
import NativeViewHost

final class DemoDesktopMenuProvider: DesktopMenuProvider, @unchecked Sendable {
    var appMenu: [MenuItemSpec] = []
    func capabilities(surface: NvSurfaceToken) throws -> DesktopMenuCapabilities {
        DesktopMenuCapabilities(hasAppMenuBar: true, hasNativeContextMenu: true, hasSystemTray: true)
    }
    func setAppMenu(surface: NvSurfaceToken, items: [MenuItemSpec]) throws { appMenu = items }
    func setWindowMenu(surface: NvSurfaceToken, surfaceId: UInt32, items: [MenuItemSpec]) throws {}
    func updateItem(surface: NvSurfaceToken, patch: MenuItemPatch) throws {
        if let idx = appMenu.firstIndex(where: { $0.id == patch.itemId }), let enabled = patch.enabled {
            appMenu[idx].enabled = enabled
        }
    }
    func showContextMenu(surface: NvSurfaceToken, req: ContextMenuRequest) throws {}
    func setTrayIcon(surface: NvSurfaceToken, spec: TrayIconSpec) throws {}
    func updateTrayIcon(surface: NvSurfaceToken, patch: TrayIconPatch) throws {}
    func removeTrayIcon(surface: NvSurfaceToken, trayId: UInt32) throws {}
    func getTrayAnchorRect(surface: NvSurfaceToken, trayId: UInt32) throws -> TrayAnchorRect? { nil }
}

let provider = DemoDesktopMenuProvider()
NvServiceRegistry.shared.registerProvider(provider, for: DesktopMenuDirectConstants.serviceId)

// #region quickstart
let menu = DesktopMenuClient()
let caps = try menu.capabilities()
if caps.hasAppMenuBar {
    try menu.setAppMenu([
        MenuItemSpec(id: 1, parentId: 0, kind: .submenu, role: .none, label: "File", accelerator: "", enabled: true, checked: false, radioGroup: 0),
        MenuItemSpec(id: 10, parentId: 1, kind: .action, role: .none, label: "Save", accelerator: "CmdOrCtrl+S", enabled: false, checked: false, radioGroup: 0),
    ])
    try menu.updateItem(MenuItemPatch(itemId: 10, label: nil, enabled: true, checked: nil))
}
// #endregion quickstart

precondition(provider.appMenu.count == 2 && provider.appMenu[1].enabled)
NvServiceRegistry.shared.clear()
print("Swift DesktopMenuClient example passed")
