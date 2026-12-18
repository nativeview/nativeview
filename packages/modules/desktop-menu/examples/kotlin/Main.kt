package io.github.nativeview.desktopmenu.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.ContextMenuRequest
import io.github.nativeview.hybrid.DesktopMenuCapabilities
import io.github.nativeview.hybrid.DesktopMenuClient
import io.github.nativeview.hybrid.DesktopMenuDirectConstants
import io.github.nativeview.hybrid.DesktopMenuProvider
import io.github.nativeview.hybrid.MenuItemKind
import io.github.nativeview.hybrid.MenuItemPatch
import io.github.nativeview.hybrid.MenuItemSpec
import io.github.nativeview.hybrid.PredefinedMenuRole
import io.github.nativeview.hybrid.TrayAnchorRect
import io.github.nativeview.hybrid.TrayIconPatch
import io.github.nativeview.hybrid.TrayIconSpec

private class DemoDesktopMenuProvider : DesktopMenuProvider {
    var appMenu: MutableList<MenuItemSpec> = mutableListOf()
    override fun capabilities(surfaceToken: Long) = DesktopMenuCapabilities(
        hasAppMenuBar = true, hasWindowMenuBar = false, hasNativeContextMenu = true,
        hasSystemTray = true, hasTrayTitle = true, hasTrayAnchorRect = true,
        hasTraySplitClicks = true, reserved = 0,
    )
    override fun setAppMenu(surfaceToken: Long, items: List<MenuItemSpec>) { appMenu = items.toMutableList() }
    override fun setWindowMenu(surfaceToken: Long, surfaceId: Int, items: List<MenuItemSpec>) {}
    override fun updateItem(surfaceToken: Long, patch: MenuItemPatch) {
        val idx = appMenu.indexOfFirst { it.id == patch.itemId }
        val enabled = patch.enabled
        if (idx >= 0 && enabled != null) {
            appMenu[idx] = appMenu[idx].copy(enabled = enabled)
        }
    }
    override fun showContextMenu(surfaceToken: Long, req: ContextMenuRequest) {}
    override fun setTrayIcon(surfaceToken: Long, spec: TrayIconSpec) {}
    override fun updateTrayIcon(surfaceToken: Long, patch: TrayIconPatch) {}
    override fun removeTrayIcon(surfaceToken: Long, trayId: Int) {}
    override fun getTrayAnchorRect(surfaceToken: Long, trayId: Int): TrayAnchorRect? = null
}

fun main() {
    val provider = DemoDesktopMenuProvider()
    NvServiceRegistry.registerProvider(DesktopMenuDirectConstants.SERVICE_ID, provider)

    // #region quickstart
    val menu = DesktopMenuClient()
    val caps = menu.capabilities()
    if (caps.hasAppMenuBar) {
        menu.setAppMenu(
            listOf(
                MenuItemSpec(1, 0, MenuItemKind.Submenu, PredefinedMenuRole.None, "File", "", true, false, 0),
                MenuItemSpec(10, 1, MenuItemKind.Action, PredefinedMenuRole.None, "Save", "CmdOrCtrl+S", false, false, 0),
            )
        )
        menu.updateItem(MenuItemPatch(itemId = 10, label = null, enabled = true, checked = null))
    }
    // #endregion quickstart

    check(provider.appMenu.size == 2 && provider.appMenu[1].enabled)
    NvServiceRegistry.clear()
    println("Kotlin DesktopMenuClient example passed")
}
