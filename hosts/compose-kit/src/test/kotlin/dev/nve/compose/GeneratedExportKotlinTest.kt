package dev.nve.compose

import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.bridge.SimpleReadableArray
import com.facebook.react.bridge.SimpleReadableMap
import com.facebook.react.uimanager.ThemedReactContext
import dev.nve.components.AdversarialShadow
import dev.nve.components.AdversarialShadowController
import dev.nve.components.AdversarialShadowHostView
import dev.nve.components.AdversarialShadowMatrixEvent
import dev.nve.components.AdversarialShadowViewManager
import dev.nve.components.CounterBadge
import dev.nve.components.CounterVariant
import dev.nve.components.DataGrid
import dev.nve.components.DataGridController
import dev.nve.components.DataGridHostView
import dev.nve.components.DataGridRowSelectEvent
import dev.nve.components.DataGridViewManager
import dev.nve.components.EmptyCanvas
import dev.nve.components.EmptyCanvasController
import dev.nve.components.EmptyCanvasHostView
import dev.nve.components.EmptyCanvasViewManager
import dev.nve.components.GridDensity
import dev.nve.components.NveCounterCard
import dev.nve.components.NveCounterCardController
import dev.nve.components.NveCounterCardCountChangeEvent
import dev.nve.components.NveCounterCardHostView
import dev.nve.components.NveCounterCardReactPackage
import dev.nve.components.NveCounterCardViewManager
import dev.nve.components.ShadowMark
import dev.nve.components.rememberNveCounterCardController
import dev.nve.host.BinReader
import dev.nve.host.BinTag
import dev.nve.host.BinWriter
import dev.nve.host.HybridRuntime
import dev.nve.host.generated.NveAbi
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * Real Kotlin + Compose compilation and behavioral verification of generated `export_rn` Android
 * `ViewManager.generated.kt` / `ReactPackage.generated.kt` and `export_compose`
 * `Composable.generated.kt` artifacts generated from `.rs` `#[nve_hybrid_spec]` fixtures.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class GeneratedExportKotlinTest {
    @get:Rule
    val compose = createComposeRule()

    private fun simpleScene(): TestScene = TestScene().node(2, 1, 0f, 0f, 200f, 80f).also {
        it.set(it.table(NveTables.Text.KEY, NveTables.Text.WORDS), 2, NveTables.Text.TEXT, "Counter")
    }

    private fun decodeBinValue(r: BinReader): Any? = when (r.peekTag()) {
        BinTag.NULL -> { r.readNull(); null }
        BinTag.BOOL -> r.readBool()
        BinTag.I64 -> r.readI64()
        BinTag.F64 -> r.readF64()
        BinTag.STR -> r.readStr()
        BinTag.BYTES -> r.readBytes()
        BinTag.ARRAY -> {
            val m = r.beginArray()
            val list = ArrayList<Any?>(m.count)
            for (i in 0 until m.count) list.add(decodeBinValue(r))
            r.end(m)
            list
        }
        BinTag.MAP -> {
            val m = r.beginMap()
            val map = LinkedHashMap<String, Any?>(m.count)
            for (i in 0 until m.count) {
                val k = r.readMapKey()
                map[k] = decodeBinValue(r)
            }
            r.end(m)
            map
        }
    }

    @Suppress("UNCHECKED_CAST")
    private fun decodeBinMap(bytes: ByteArray): Map<String, Any?> {
        val r = BinReader(bytes)
        assertEquals(BinTag.MAP, r.peekTag())
        val map = decodeBinValue(r) as Map<String, Any?>
        r.expectEnd()
        return map
    }

    @Test
    fun generatedComposeWrapperEncodesPropsDispatchesCommandsAndHandlesEvents() {
        val host = FakeRuntimeHost(simpleScene())
        val inner = NveSurfaceController(host)
        val controller = NveCounterCardController(inner)
        val received = ArrayList<NveCounterCardCountChangeEvent>()
        var resets = 0

        compose.setContent {
            NveCounterCard(
                initialCount = 5,
                accentColor = "#2563EB",
                variant = CounterVariant.Outline,
                stepScale = 1.5f,
                disabled = true,
                onCountChange = { received.add(it) },
                onReset = { resets++ },
                modifier = Modifier.size(200.dp, 80.dp),
                controller = controller,
            )
        }
        compose.waitForIdle()

        assertTrue("props encoded and pushed via setProps", host.propsHistory.isNotEmpty())
        val props = decodeBinMap(host.propsHistory.last())
        assertEquals(6, props.size)
        assertEquals(5L, props["initial_count"])
        assertEquals("#2563EB", props["accent_color"])
        assertEquals(1L, props["variant"])
        assertEquals(1.5, props["step_scale"] as Double, 1e-6)
        assertEquals(true, props["disabled"])
        assertNull(props["badge"])

        controller.setCount(42)
        val cmdRing = host.rings.last { it.table(0) == NveAbi.TABLE_CUSTOM }
        assertEquals("set_count", cmdRing.customName(0))
        assertEquals(mapOf("value" to 42L), decodeBinMap(cmdRing.customData(0)))

        val payload = BinWriter().apply {
            val pm = beginMap(2)
            writeMapKey("count"); writeI64(12)
            writeMapKey("delta"); writeI64(3)
            end(pm)
        }.toByteArray()
        host.enqueueEmitted {
            it.custom(0, 1L, "on_count_change", payload)
            it.custom(0, 2L, "on_reset", null)
        }
        compose.runOnIdle { inner.render() }
        compose.waitForIdle()
        assertEquals(listOf(NveCounterCardCountChangeEvent(count = 12, delta = 3, badge = null)), received)
        assertEquals(1, resets)

        assertNull(NveCounterCardCountChangeEvent.fromBinBytes(ByteArray(0)))
        assertNull(NveCounterCardCountChangeEvent.fromBinBytes(byteArrayOf(0x7F)))

        val measured = controller.measureSurface(maxWidthDp = 240f)
        assertNotNull(measured)
        assertEquals(120f, measured!!.width, 1e-3f)
        assertEquals(44f, measured.height, 1e-3f)
    }

    @Test
    fun rememberCounterCardControllerSwitchesSourceAndReappliesProps() {
        val host = FakeRuntimeHost(simpleScene())
        var activeSource: NveSource by mutableStateOf(NveSource.App("/app/v1.so"))

        compose.setContent {
            val ctrl = rememberNveCounterCardController(
                source = activeSource,
                hostFactory = { _, _, _, _, _ -> host },
            )
            NveCounterCard(
                initialCount = 7,
                controller = ctrl,
                source = activeSource,
            )
        }
        compose.waitForIdle()
        assertEquals(listOf<NveSource>(NveSource.App("/app/v1.so")), host.started)
        val propsAfterV1 = host.propsHistory.size
        assertTrue(propsAfterV1 >= 1)

        activeSource = NveSource.App("/app/v2.so", carryState = true)
        compose.waitForIdle()
        assertEquals(
            listOf<NveSource>(NveSource.App("/app/v1.so"), NveSource.App("/app/v2.so", carryState = true)),
            host.started,
        )
        assertTrue("props re-applied after source switch", host.propsHistory.size > propsAfterV1)
        assertEquals(7L, decodeBinMap(host.propsHistory.last())["initial_count"])
    }

    @Test
    fun generatedRnViewManagerAndReactPackageEncodeBinaryPropsAndDispatchFabricEvents() {
        val app = RuntimeEnvironment.getApplication()
        val reactContext = ThemedReactContext(app)
        val pkg = NveCounterCardReactPackage()
        val managers = pkg.createViewManagers(ReactApplicationContext(app))
        assertEquals(1, managers.size)
        assertEquals("NveCounterCard", managers[0].getName())

        val manager = NveCounterCardViewManager()
        val view = NveCounterCardHostView(reactContext).apply { id = 77 }
        assertTrue(manager.getExportedCustomDirectEventTypeConstants().containsKey("topCountChange"))
        assertTrue(manager.getExportedCustomDirectEventTypeConstants().containsKey("topReset"))

        manager.setInitialCount(view, 9)
        manager.setAccentColor(view, "#112233")
        manager.setVariant(view, 2)
        manager.setStepScale(view, 2.5f)
        manager.setDisabled(view, false)
        manager.setBadge(
            view,
            SimpleReadableMap(
                mapOf(
                    "badgeLabel" to "PRO",
                    "badgeColor" to 0xFF112233L.toDouble(),
                    "variant" to 1,
                ),
            ),
        )
        val decoded = decodeBinMap(view.currentPropsBinary())
        assertEquals(9L, decoded["initial_count"])
        assertEquals("#112233", decoded["accent_color"])
        assertEquals(2L, decoded["variant"])
        assertEquals(2.5, decoded["step_scale"] as Double, 1e-6)
        assertEquals(false, decoded["disabled"])
        @Suppress("UNCHECKED_CAST")
        val decodedBadge = decoded["badge"] as Map<String, Any?>
        assertEquals("PRO", decodedBadge["badge_label"])
        assertEquals(0xFF112233L, decodedBadge["badge_color"])
        assertEquals(1L, decodedBadge["variant"])

        val payload = BinWriter().apply {
            val pm = beginMap(3)
            writeMapKey("count"); writeI64(21)
            writeMapKey("delta"); writeI64(-4)
            writeMapKey("badge")
            val bm = beginMap(3)
            writeMapKey("badge_label"); writeStr("VIP")
            writeMapKey("badge_color"); writeI64(0xFF112233L)
            writeMapKey("variant"); writeI64(2)
            end(bm)
            end(pm)
        }.toByteArray()
        manager.dispatchEmittedEvent(reactContext, view, "on_count_change", payload)
        manager.dispatchEmittedEvent(reactContext, view, "on_reset", ByteArray(0))
        assertEquals(2, reactContext.recordedEvents.size)
        assertEquals(77, reactContext.recordedEvents[0].targetTag)
        assertEquals("topCountChange", reactContext.recordedEvents[0].eventName)
        assertEquals(21, reactContext.recordedEvents[0].payload["count"])
        assertEquals(-4, reactContext.recordedEvents[0].payload["delta"])
        @Suppress("UNCHECKED_CAST")
        val evBadge = reactContext.recordedEvents[0].payload["badge"] as Map<String, Any?>
        assertEquals("VIP", evBadge["badgeLabel"])
        assertEquals(0xFF112233L.toDouble(), evBadge["badgeColor"])
        assertEquals(2, evBadge["variant"])
        assertEquals("topReset", reactContext.recordedEvents[1].eventName)

        // Corrupt binary event payload aborts cleanly and NEVER dispatches a partial WritableMap
        reactContext.recordedEvents.clear()
        manager.emitCountChange(reactContext, view, payload.copyOf(payload.size - 2))
        manager.emitCountChange(reactContext, view, payload + byteArrayOf(0))
        assertTrue("corrupt event payloads never dispatch", reactContext.recordedEvents.isEmpty())

        manager.onDropViewInstance(view)
    }

    @Test
    fun dataGridAndAdversarialShadowAndEmptyCanvasCompileAndExecuteCleanly() {
        val reactContext = ThemedReactContext(RuntimeEnvironment.getApplication())
        val gridManager = DataGridViewManager()
        val gridView = DataGridHostView(reactContext).apply { id = 88 }

        val colsArr = SimpleReadableArray(listOf("Name", "Score"))
        val metaMap = SimpleReadableMap(mapOf("page" to 2, "tag" to "ok"))
        gridManager.setDensity(gridView, 2)
        gridManager.setRowHeight(gridView, 52.5)
        gridManager.setColumns(gridView, colsArr)
        gridManager.setMeta(gridView, metaMap)
        colsArr.mutateClear()
        metaMap.mutateClear()

        val tx1 = decodeBinMap(gridView.currentPropsBinary())
        assertEquals(listOf("Name", "Score"), tx1["columns"])
        @Suppress("UNCHECKED_CAST")
        val decodedMeta = tx1["meta"] as Map<String, Any?>
        assertEquals(2.0, decodedMeta["page"] as Double, 1e-6)
        assertEquals("ok", decodedMeta["tag"])

        val rowSelectPayload = BinWriter().apply {
            val pm = beginMap(3)
            writeMapKey("row_index"); writeI64(4)
            writeMapKey("note"); writeStr("picked")
            writeMapKey("extra"); writeNull()
            end(pm)
        }.toByteArray()
        val decodedRow = DataGridRowSelectEvent.fromBinBytes(rowSelectPayload)
        assertNotNull(decodedRow)
        assertEquals(4, decodedRow!!.rowIndex)
        assertEquals("picked", decodedRow.note)
        assertEquals(HybridRuntime.DynamicValue.NULL, decodedRow.extra)

        val emptyComposeHost = FakeRuntimeHost(simpleScene())
        val gridComposeHost = FakeRuntimeHost(simpleScene())
        val advComposeHost = FakeRuntimeHost(simpleScene())
        val dynItem = HybridRuntime.DynamicValue.of(BinWriter().apply { writeI64(99) }.toByteArray())
        compose.setContent {
            DataGrid(
                density = GridDensity.Relaxed,
                rowHeight = 48.0,
                columns = listOf("A", "B"),
                meta = dynItem,
                controller = DataGridController(NveSurfaceController(gridComposeHost)),
            )
            EmptyCanvas(controller = EmptyCanvasController(NveSurfaceController(emptyComposeHost)))
            AdversarialShadow(
                count = null,
                list = listOf(listOf(10, 20), listOf(30)),
                m = listOf(dynItem),
                mark = ShadowMark.V2,
                obj = HybridRuntime.DynamicValue.NULL,
                controller = AdversarialShadowController(NveSurfaceController(advComposeHost)),
            )
        }
        compose.waitForIdle()
        assertTrue(gridComposeHost.propsHistory.isNotEmpty())
        assertTrue("EmptyCanvas must not call setProps", emptyComposeHost.propsHistory.isEmpty())
        val advProps = decodeBinMap(advComposeHost.propsHistory.last())
        assertTrue("null count explicitly written to reset Some(3) -> None", advProps.containsKey("count"))
        assertNull(advProps["count"])
        assertEquals("\$price \"quoted\"", advProps["w"])

        val advManager = AdversarialShadowViewManager()
        val advView = AdversarialShadowHostView(reactContext)
        advManager.onDropViewInstance(advView)
        val emptyManager = EmptyCanvasViewManager()
        val emptyView = EmptyCanvasHostView(reactContext)
        emptyManager.onDropViewInstance(emptyView)
        gridManager.onDropViewInstance(gridView)
    }
}
