package io.github.nativeview.desktopmenu

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.BarEdge
import io.github.nativeview.hybrid.ContextMenuRequest
import io.github.nativeview.hybrid.DesktopMenuCapabilities
import io.github.nativeview.hybrid.DesktopMenuClient
import io.github.nativeview.hybrid.DesktopMenuContextMenuClosedEvent
import io.github.nativeview.hybrid.DesktopMenuDirectConstants
import io.github.nativeview.hybrid.DesktopMenuMenuActionEvent
import io.github.nativeview.hybrid.DesktopMenuProvider
import io.github.nativeview.hybrid.DesktopMenuTrayActivatedEvent
import io.github.nativeview.hybrid.DesktopMenuTrayAvailabilityChangedEvent
import io.github.nativeview.hybrid.MenuEventSource
import io.github.nativeview.hybrid.MenuItemKind
import io.github.nativeview.hybrid.MenuItemPatch
import io.github.nativeview.hybrid.MenuItemSpec
import io.github.nativeview.hybrid.PredefinedMenuRole
import io.github.nativeview.hybrid.TrayAnchorRect
import io.github.nativeview.hybrid.TrayIconPatch
import io.github.nativeview.hybrid.TrayIconSpec
import io.github.nativeview.hybrid.TrayTrigger
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger

private class MemoryDesktopMenuProvider : DesktopMenuProvider {
    var appMenu: MutableList<MenuItemSpec> = mutableListOf()
    val windowMenus: MutableMap<Int, List<MenuItemSpec>> = mutableMapOf()
    val trays: MutableMap<Int, TrayIconSpec> = mutableMapOf()
    var lastContext: ContextMenuRequest? = null

    override fun capabilities(surfaceToken: Long) = DesktopMenuCapabilities(
        hasAppMenuBar = true,
        hasWindowMenuBar = true,
        hasNativeContextMenu = true,
        hasSystemTray = true,
        hasTrayTitle = true,
        hasTrayAnchorRect = true,
        hasTraySplitClicks = true,
        reserved = 0,
    )

    override fun setAppMenu(surfaceToken: Long, items: List<MenuItemSpec>) {
        appMenu = items.toMutableList()
    }

    override fun setWindowMenu(surfaceToken: Long, surfaceId: Int, items: List<MenuItemSpec>) {
        windowMenus[surfaceId] = items
    }

    override fun updateItem(surfaceToken: Long, patch: MenuItemPatch) {
        val idx = appMenu.indexOfFirst { it.id == patch.itemId }
        if (idx < 0) throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "unknown item")
        val cur = appMenu[idx]
        appMenu[idx] = cur.copy(
            label = patch.label ?: cur.label,
            enabled = patch.enabled ?: cur.enabled,
            checked = patch.checked ?: cur.checked,
        )
    }

    override fun showContextMenu(surfaceToken: Long, req: ContextMenuRequest) {
        if (req.requestId == 0L) throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "zero id")
        lastContext = req
    }

    override fun setTrayIcon(surfaceToken: Long, spec: TrayIconSpec) {
        if (spec.trayId == 0) throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "zero tray")
        trays[spec.trayId] = spec
    }

    override fun updateTrayIcon(surfaceToken: Long, patch: TrayIconPatch) {
        val cur = trays[patch.trayId]
            ?: throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "unknown tray")
        trays[patch.trayId] = cur.copy(
            title = patch.title ?: cur.title,
            tooltip = patch.tooltip ?: cur.tooltip,
            visible = patch.visible ?: cur.visible,
        )
    }

    override fun removeTrayIcon(surfaceToken: Long, trayId: Int) {
        trays.remove(trayId)
    }

    override fun getTrayAnchorRect(surfaceToken: Long, trayId: Int): TrayAnchorRect? {
        if (!trays.containsKey(trayId)) return null
        return TrayAnchorRect(
            x = 1200f, y = 0f, width = 24f, height = 24f, scaleFactor = 2f,
            displayId = 1, barEdge = BarEdge.Top, isExact = true, reserved0 = 0, reserved1 = 0,
        )
    }
}

private class WireDesktopMenuTransport : NvTransport {
    val backend = MemoryDesktopMenuProvider()
    private val listeners = CopyOnWriteArrayList<NvTransport.EventListener>()
    val unsubCount = AtomicInteger(0)

    val subscriberCount: Int get() = listeners.size

    fun emit(eventId: Int, payload: ByteArray) {
        for (fn in listeners) fn.onEvent(eventId, 0, payload)
    }

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            DesktopMenuDirectConstants.METHOD_CAPABILITIES -> {
                backend.capabilities(0L).encodeWire(w)
                w.toByteArray()
            }
            DesktopMenuDirectConstants.METHOD_SET_TRAY_ICON -> {
                val r = WireCodec.Reader(request)
                val spec = TrayIconSpec.decodeWire(r)
                r.requireEnd()
                backend.setTrayIcon(0L, spec)
                ByteArray(0)
            }
            DesktopMenuDirectConstants.METHOD_GET_TRAY_ANCHOR_RECT -> {
                val r = WireCodec.Reader(request)
                val id = r.readU32()
                r.requireEnd()
                val rect = backend.getTrayAnchorRect(0L, id)
                if (rect != null) {
                    w.putBool(true)
                    rect.encodeWire(w)
                } else {
                    w.putBool(false)
                }
                w.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unsupported")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription {
        listeners.add(listener)
        return NvTransport.EventSubscription {
            if (listeners.remove(listener)) unsubCount.incrementAndGet()
        }
    }
}

class DesktopMenuClientTest {
    @After
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    @Test
    fun inProcessAndDefaultRegistry() {
        NvServiceRegistry.clear()
        val provider = MemoryDesktopMenuProvider()
        NvServiceRegistry.registerProvider(DesktopMenuDirectConstants.SERVICE_ID, provider)

        val client = DesktopMenuClient()
        assertTrue(client.capabilities().hasAppMenuBar)
        assertTrue(client.capabilities().hasSystemTray)

        val items = listOf(
            MenuItemSpec(1, 0, MenuItemKind.Submenu, PredefinedMenuRole.None, "File", "", true, false, 0),
            MenuItemSpec(10, 1, MenuItemKind.Action, PredefinedMenuRole.None, "Save", "CmdOrCtrl+S", true, false, 0),
        )
        client.setAppMenu(items)
        client.setWindowMenu(1, items)
        client.updateItem(MenuItemPatch(10, "Save*", false, null))
        assertEquals("Save*", provider.appMenu[1].label)
        assertFalse(provider.appMenu[1].enabled)

        client.showContextMenu(ContextMenuRequest(7L, 1, 120f, 48f, listOf(items[1])))
        assertEquals(7L, provider.lastContext?.requestId)

        client.setTrayIcon(
            TrayIconSpec(1, "NV", "NativeView", "NativeView", emptyList(), true, true, false, emptyList())
        )
        client.updateTrayIcon(TrayIconPatch(1, "NV (3)", null, null))
        assertEquals("NV (3)", provider.trays[1]?.title)
        assertNotNull(client.getTrayAnchorRect(1))
        client.removeTrayIcon(1)
        assertNull(client.getTrayAnchorRect(1))
    }

    @Test
    fun wireTransportEventsFanOutUnsubscribeAndMalformed() = runBlocking {
        val tx = WireDesktopMenuTransport()
        val client = DesktopMenuClient(tx)
        assertTrue(client.capabilities().hasAppMenuBar)

        client.setTrayIcon(
            TrayIconSpec(2, "Status", "", "Status", emptyList(), true, true, false, emptyList())
        )
        assertEquals(BarEdge.Top, client.getTrayAnchorRect(2)?.barEdge)
        assertNull(client.getTrayAnchorRect(99))

        val actionsA = async { client.menuAction.take(2).toList() }
        val actionsB = async { client.menuAction.take(1).toList() }
        val closed = async { client.contextMenuClosed.first() }
        val activated = async { client.trayActivated.first() }
        val avail = async { client.trayAvailabilityChanged.first() }

        var spins = 0
        while (tx.subscriberCount < 5 && spins < 50) {
            yield()
            spins++
        }
        assertEquals(5, tx.subscriberCount)

        // Malformed payload is silently skipped.
        tx.emit(DesktopMenuDirectConstants.EVENT_MENU_ACTION, byteArrayOf(0xFF.toByte()))

        val wAction1 = WireCodec.Writer().also {
            DesktopMenuMenuActionEvent(MenuEventSource.AppMenuBar, 1, 10).encodeWire(it)
        }
        tx.emit(DesktopMenuDirectConstants.EVENT_MENU_ACTION, wAction1.toByteArray())

        val wClosed = WireCodec.Writer().also {
            DesktopMenuContextMenuClosedEvent(7L).encodeWire(it)
        }
        tx.emit(DesktopMenuDirectConstants.EVENT_CONTEXT_MENU_CLOSED, wClosed.toByteArray())

        val rect = TrayAnchorRect(1200f, 0f, 24f, 24f, 2f, 1, BarEdge.Top, true, 0, 0)
        val wAct = WireCodec.Writer().also {
            DesktopMenuTrayActivatedEvent(2, TrayTrigger.LeftClick, rect).encodeWire(it)
        }
        tx.emit(DesktopMenuDirectConstants.EVENT_TRAY_ACTIVATED, wAct.toByteArray())

        val wAvail = WireCodec.Writer().also {
            DesktopMenuTrayAvailabilityChangedEvent(true).encodeWire(it)
        }
        tx.emit(DesktopMenuDirectConstants.EVENT_TRAY_AVAILABILITY_CHANGED, wAvail.toByteArray())

        assertEquals(listOf(10), actionsB.await().map { it.itemId })

        val wAction2 = WireCodec.Writer().also {
            DesktopMenuMenuActionEvent(MenuEventSource.TrayMenu, 0, 11).encodeWire(it)
        }
        tx.emit(DesktopMenuDirectConstants.EVENT_MENU_ACTION, wAction2.toByteArray())

        assertEquals(listOf(10, 11), actionsA.await().map { it.itemId })
        assertEquals(7L, closed.await().requestId)
        assertEquals(TrayTrigger.LeftClick, activated.await().trigger)
        assertTrue(avail.await().available)
        assertEquals(0, tx.subscriberCount)
        assertEquals(5, tx.unsubCount.get())
    }
}
