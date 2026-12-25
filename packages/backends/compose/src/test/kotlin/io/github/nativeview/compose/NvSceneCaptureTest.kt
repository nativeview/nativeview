package io.github.nativeview.compose

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.text.font.FontListFontFamily
import androidx.compose.ui.unit.Density
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.FieldKind
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvMaskImageView
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotSame
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.nio.ByteBuffer

class NvSceneCaptureTest {
    private val customTableKey = Key64.of("nv.test.custom_paint")
    private val customResKind = Key64.of("nv.res.test_blob")
    private val customResField = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)
    private val press = NvTables.Values.InteractionEventSet.PRESS

    @Immutable
    private data class BlobSnapshot(
        val payload: NvImmutableBytes?,
        override val resourceId: Int,
    ) : NvComponentSnapshot

    private val customComponent = object : NvComposePaintComponent {
        override val tableKey: Key64 = customTableKey

        override fun capture(
            scene: SceneReader,
            table: TableReader,
            nodeIndex: Int,
            resources: NvResourceLookup,
            prev: NvComponentSnapshot?,
            reusable: (Int) -> Boolean,
        ): NvComponentSnapshot {
            val r = scene.rowOf(table, nodeIndex)
            if (r < 0) return BlobSnapshot(null, 0)
            val resId = table.u32(r, customResField)
            val prevBlob = prev as? BlobSnapshot
            val payload = if (prevBlob?.payload != null && prevBlob.resourceId == resId && reusable(resId)) {
                prevBlob.payload
            } else if (resId == 0) {
                null
            } else {
                val res = resources.resource(resId)
                if (res == null || res.kind != customResKind) {
                    null
                } else {
                    NvImmutableBytes(ByteArray(res.bytes.remaining()).also { res.bytes.duplicate().get(it) })
                }
            }
            return BlobSnapshot(payload, resId)
        }

        override fun createPainter(): NvComposeComponentPainter = object : NvComposeComponentPainter {
            override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) = Unit
        }
    }

    private fun testRegistry(): NvComposeComponentRegistry = NvComposeComponentRegistry().register(customComponent)

    /** Root(1) → column(2) → [title(3), input(4), image(5), scroll(6) → [row(7)], canvas(8), button(9)]. */
    private fun showcase(scene: TestScene = TestScene()): TestScene {
        scene.node(2, 1, 5f, 5f, 300f, 400f)
            .node(3, 2, 10f, 20f, 90f, 24f)
            .node(4, 2, 10f, 50f, 200f, 40f)
            .node(5, 2, 10f, 100f, 64f, 64f)
            .node(6, 2, 10f, 170f, 200f, 80f)
            .node(7, 6, 10f, 170f, 200f, 150f)
            .node(8, 2, 10f, 260f, 120f, 40f)
            .node(9, 2, 10f, 310f, 120f, 44f)
        val visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        scene.set(visual, 1, NvTables.Visual.BACKGROUND, 0xFF2A170F.toInt())
        scene.set(visual, 2, NvTables.Visual.BACKGROUND, 0xFF0000FF.toInt())
            .set(visual, 2, NvTables.Visual.BORDER_COLOR, 0x80FFFFFF.toInt())
            .set(visual, 2, NvTables.Visual.BORDER_WIDTH, 2f)
            .set(visual, 2, NvTables.Visual.BORDER_RADIUS, 12f)
            .set(visual, 2, NvTables.Visual.OPACITY, 0.5f)
            .set(visual, 2, NvTables.Visual.Z_INDEX, -3)
        scene.set(visual, 8, NvTables.Visual.OPACITY, 1f)
            .set(visual, 8, NvTables.Visual.VISIBILITY, NvTables.Values.Visibility.HIDDEN)
        val typo = scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
        scene.set(typo, 2, NvTables.Typography.COLOR, 0xFF00FF00.toInt())
            .set(typo, 2, NvTables.Typography.FONT_SIZE, 20f)
            .set(typo, 3, NvTables.Typography.FONT_WEIGHT, 700)
            .set(typo, 3, NvTables.Typography.FONT_SIZE, 24f)
        val text = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(text, 3, NvTables.Text.TEXT, "Hello \uD83D\uDE80").set(text, 4, NvTables.Text.TEXT, "Sub").set(text, 7, NvTables.Text.TEXT, "Row").set(text, 9, NvTables.Text.TEXT, "Submit")
        val scroll = scene.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        scene.set(scroll, 6, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
        val custom = scene.table(customTableKey, 1)
        scene.set(custom, 8, customResField, 2).primary(8, 4)
        val interaction = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        scene.setEvents(interaction, 9, NvTables.Interaction.EVENTS_WORD, press)
            .setEvents(interaction, 3, NvTables.Interaction.EVENTS_WORD, press)
            .set(interaction, 3, NvTables.Interaction.DISABLED, 1)
        val a11y = scene.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        scene.set(a11y, 9, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON).set(a11y, 9, NvTables.Accessibility.LABEL, "Submit form")
            .set(a11y, 9, NvTables.Accessibility.CURRENT, NvTables.Values.AriaCurrent.PAGE)
            .set(a11y, 7, NvTables.Accessibility.HIDDEN, 1)
        val debug = scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        scene.set(debug, 9, NvTables.DebugId.TEST_ID, "submit-btn")
        return scene
    }

    private inner class Resources(var draw: ByteBuffer) : NvResourceLookup {
        val calls = ArrayList<Int>()

        override fun resource(id: Int): NvResource? {
            calls.add(id)
            return when (id) {
                2 -> NvResource(customResKind, draw)
                else -> null
            }
        }
    }

    @Test
    fun capturesKindsGeometryStylesAndSemantics() {
        val res = Resources(ByteBuffer.wrap(byteArrayOf(1, 2, 3)))
        val snap = capture(showcase(), res, components = testRegistry())
        assertEquals(0xFF2A170F.toInt(), snap.rootBox.background)
        assertEquals(listOf(0x1000002), snap.rootChildren)
        val column = snap.at(0x1000002)
        assertEquals(NvNodeKind.CONTAINER, column.kind)
        assertEquals(
            NvBox(
                background = 0xFF0000FF.toInt(),
                borderColor = 0x80FFFFFF.toInt(),
                borderWidth = 2f,
                radius = 12f,
                opacity = 0.5f,
                zIndex = -3,
                visible = true,
            ),
            column.box,
        )
        assertEquals(listOf(3, 4, 5, 6, 8, 9).map { 0x1000000 or it }, column.children)
        val title = snap.at(0x1000003)
        assertEquals(NvNodeKind.TEXT, title.kind)
        assertEquals("Hello \uD83D\uDE80", title.text)
        assertEquals(5f to 15f, title.x to title.y)  // relative to the column at (5, 5)
        assertEquals(
            NvTextStyle(
                color = 0xFF00FF00.toInt(),
                fontSize = 24f,
                fontWeight = 700,
                baseDirection = NvRuntimeAbi.BASE_DIR_LTR,
            ),
            title.textStyle,
        )
        assertEquals(SceneSemantics.DEFAULT_FONT_WEIGHT, snap.at(0x1000009).textStyle.fontWeight, "siblings do not inherit overrides")
        assertFalse(title.pressable, "disabled interaction is not pressable")
        assertTrue(title.semantics.disabled)
        val sub = snap.at(0x1000004)
        assertEquals(NvNodeKind.TEXT, sub.kind)
        assertEquals(20f, sub.textStyle.fontSize, "inherits the column's size")
        assertEquals(NvNodeKind.CONTAINER, snap.at(0x1000005).kind)
        val scroll = snap.at(0x1000006)
        assertEquals(NvNodeKind.SCROLL, scroll.kind)
        assertEquals(NvTables.Values.ScrollAxes.HORIZONTAL, scroll.scrollAxes)
        assertTrue(scroll.scrollsHorizontally && !scroll.scrollsVertically)
        assertEquals(200f to 150f, scroll.scrollContentWidth to scroll.scrollContentHeight)
        val row = snap.at(0x1000007)
        assertEquals(0f to 0f, row.x to row.y, "scroll content is relative to the scroll container")
        assertNull(row.semantics.role, "absent optional AriaRole is null, not BUTTON")
        assertTrue(row.semantics.hidden)
        val customNode = snap.at(0x1000008)
        val blob = customNode.component as BlobSnapshot
        assertArrayEquals(byteArrayOf(1, 2, 3), blob.payload?.bytes)
        assertFalse(customNode.box.visible)
        val button = snap.at(0x1000009)
        assertTrue(button.pressable)
        assertEquals(NvSemantics(NvTables.Values.AriaRole.BUTTON, "Submit form", "", "submit-btn", current = NvTables.Values.AriaCurrent.PAGE), button.semantics)
        assertEquals(NvNodeKind.TEXT, button.kind)
    }

    @Test
    fun resourcesAreCopiedOutOfTheFrameAndReusedOnlyWhileProvablyUnchanged() {
        val draw = ByteBuffer.allocateDirect(3).put(byteArrayOf(4, 5, 6)).flip() as ByteBuffer
        val res = Resources(draw)
        val reg = testRegistry()
        val state = capture(showcase(TestScene(frameId = 1)), res, components = reg)
        draw.put(0, 9)  // the frame's buffer is reused by the next frame: the state must not alias it
        val firstDraw = (state.at(0x1000008).component as BlobSnapshot).payload
        assertArrayEquals(byteArrayOf(4, 5, 6), firstDraw?.bytes)

        res.calls.clear()
        capture(showcase(TestScene(frameId = 2)), res, state, reg)
        assertSame(firstDraw, (state.at(0x1000008).component as BlobSnapshot).payload)
        assertTrue(res.calls.isEmpty(), "unchanged resources are not re-read")

        // Same id, new bytes (ephemeral rewrite / recycled slot): listed in dirty_resources.
        capture(showcase(TestScene(frameId = 3)).also { it.dirtyResources.add(2) }, res, state, reg)
        assertArrayEquals(byteArrayOf(9, 5, 6), (state.at(0x1000008).component as BlobSnapshot).payload?.bytes, "dirty payload re-read")

        // A skipped frame may have redefined anything: re-read everything.
        res.calls.clear()
        capture(showcase(TestScene(frameId = 5)), res, state, reg)
        assertEquals(setOf(2), res.calls.toSet(), "frame gap re-reads every resource")
        // A new epoch reuses ids for unrelated resources.
        res.calls.clear()
        capture(showcase(TestScene(frameId = 6, epoch = 1)), res, state, reg)
        assertEquals(setOf(2), res.calls.toSet(), "epoch change re-reads every resource")
    }

    /**
     * P0: a resource rewritten in place (same id, new bytes) leaves its users' rows clean. Only
     * `dirty_resources` names it; the `resource -> nodes` index must rebuild every clean user.
     */
    @Test
    fun cleanNodesBoundToARewrittenResourceAreRebuilt() {
        val res = Resources(ByteBuffer.wrap(byteArrayOf(4, 5, 6)))
        val reg = testRegistry()
        val state = capture(showcase(TestScene(frameId = 1)), res, components = reg)
        val title = state.at(0x1000003)
        res.draw = ByteBuffer.wrap(byteArrayOf(7))
        res.calls.clear()
        capture(showcase(TestScene(frameId = 2)).also { it.dirty = intArrayOf(); it.dirtyResources.add(2) }, res, state, reg)
        assertArrayEquals(byteArrayOf(7), (state.at(0x1000008).component as BlobSnapshot).payload?.bytes, "component resource user rebuilt")
        assertEquals(listOf(2), res.calls, "only the rewritten resource is re-read")
        assertSame(title, state.at(0x1000003), "nodes bound to nothing dirty are untouched")

        // A user that is also content-dirty is rebuilt once, not twice.
        res.calls.clear()
        capture(showcase(TestScene(frameId = 3)).also { it.dirty = intArrayOf(8); it.dirtyResources.add(2) }, res, state, reg)
        assertEquals(listOf(2), res.calls, "dirty + resource-dirty node read once")
        // A removed user leaves the index: rewriting its resource rebuilds nothing.
        res.calls.clear()
        capture(showcase(TestScene(frameId = 4)).also { it.dirty = intArrayOf(); it.removed.add(0x1000008) }, res, state, reg)
        capture(showcase(TestScene(frameId = 5)).also { it.dirty = intArrayOf(); it.dirtyResources.add(2) }, res, state, reg)
        assertTrue(res.calls.isEmpty(), "no users left for resource 2: ${res.calls}")
    }

    @Test
    fun nonFiniteGeometryAndPaintAreSanitized() {
        val scene = TestScene().node(2, 1, Float.NaN, 0f, Float.POSITIVE_INFINITY, Float.NaN)
        val visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        scene.set(visual, 2, NvTables.Visual.OPACITY, Float.NaN).set(visual, 2, NvTables.Visual.BORDER_RADIUS, Float.NaN)
            .set(visual, 2, NvTables.Visual.BORDER_WIDTH, Float.NEGATIVE_INFINITY)
        val typo = scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
        scene.set(typo, 2, NvTables.Typography.FONT_SIZE, Float.NaN)
        val text = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(text, 2, NvTables.Text.TEXT, "x")
        val n = capture(scene, { null }).at(0x1000002)
        assertEquals(listOf(0f, 0f, 0f, 0f), listOf(n.x, n.y, n.width, n.height))
        assertEquals(NvBox(opacity = 1f), n.box)
        assertEquals(SceneSemantics.DEFAULT_FONT_SIZE, n.textStyle.fontSize)
    }

    @Test
    fun brokenOrForeignResourcesRenderEmpty() {
        val reg = testRegistry()
        val foreignKind = Key64.of("nv.res.foreign_blob")
        val foreignCustom = capture(showcase(), { id ->
            if (id == 2) NvResource(foreignKind, ByteBuffer.allocate(4)) else null
        }, components = reg)
        assertNull((foreignCustom.at(0x1000008).component as BlobSnapshot).payload, "foreign kind rejected for component")
        val noLookup = capture(showcase(), { null }, components = reg)
        assertNull((noLookup.at(0x1000008).component as BlobSnapshot).payload)
    }

    @Test
    fun removedNodesLeaveTheState() {
        val res = Resources(ByteBuffer.allocate(0))
        val state = capture(showcase(), res)
        // A frame gap reconciles everything: nodes no longer live are gone.
        capture(TestScene(frameId = 3).node(2, 1, 0f, 0f, 10f, 10f), res, state)
        assertEquals(setOf(0x1000002), state.ids)
        assertEquals(3L, state.frameId)
        assertTrue(state.usersOf(1).isEmpty(), "removed nodes leave the resource index")
    }

    @Test
    fun chainedFramesRebuildOnlyWhatChanged() {
        val res = Resources(ByteBuffer.allocate(0))
        val state = capture(showcase(TestScene(frameId = 1)), res)
        val before = state.ids.associateWith { state.at(it) }
        val rootChildren = state.rootChildren
        assertFalse(NvSceneCapture.capture(showcase(TestScene(frameId = 1)).reader(), res, state), "a redelivered frame is a no-op")

        // Frame 2: only the title is content-dirty, the button moved, row 7 was removed.
        val next = showcase(TestScene(frameId = 2))
        next.node(9, 2, 40f, 330f, 120f, 44f)  // its new rect (parent-relative 35, 325)
        next.set(next.table(NvTables.Text.KEY, NvTables.Text.WORDS), 3, NvTables.Text.TEXT, "Edited")
        next.dirty = intArrayOf(3)
        next.moved = intArrayOf(9)
        next.removed.add(0x1000007)
        capture(next, res, state)
        assertEquals("Edited", state.at(0x1000003).text, "dirty node rebuilt")
        assertSame(before[0x1000004], state.at(0x1000004), "untouched node reused as is")
        assertSame(before[0x1000005], state.at(0x1000005))
        val button = state.at(0x1000009)
        assertNotSame(before[0x1000009], button)
        assertEquals(35f to 325f, button.x to button.y, "moved node gets its new geometry")
        assertSame(before.getValue(0x1000009).semantics, button.semantics, "a moved node keeps its content")
        assertFalse(0x1000007 in state.ids, "removed node dropped")
        assertSame(rootChildren, state.rootChildren, "a clean root is kept")
    }

    @Test
    fun runtimeScrollOffsetsReachTheState() {
        val res = Resources(ByteBuffer.allocate(0))
        val state = capture(showcase().scroll(6, 30f, 0f), res)
        assertEquals(NvScrollOffset(30f, 0f), state.at(0x1000006).scrollOffset)
        assertEquals(NvScrollOffset.ZERO, state.at(0x1000002).scrollOffset, "unscrolled containers are at 0")
        val scroll = state.at(0x1000006)
        capture(showcase(TestScene(frameId = 2)).scroll(6, 30f, 0f).also { it.dirty = intArrayOf() }, res, state)
        assertSame(scroll, state.at(0x1000006), "an unchanged offset leaves the node untouched")
        capture(showcase(TestScene(frameId = 3)).scroll(6, 0f, 45f).also { it.dirty = intArrayOf() }, res, state)
        assertEquals(NvScrollOffset(0f, 45f), state.at(0x1000006).scrollOffset, "a clean container follows its new offset")
        capture(showcase(TestScene(frameId = 4)).also { it.dirty = intArrayOf() }, res, state)
        assertEquals(NvScrollOffset.ZERO, state.at(0x1000006).scrollOffset, "scrolled back to the origin")
    }

    @Test
    fun scrollContentExtentUpdatesOnlyWhenChildOrContainerGeometryChanges() {
        val res = Resources(ByteBuffer.allocate(0))
        val state = capture(showcase(TestScene(frameId = 1)), res)
        val initialScroll = state.at(0x1000006)
        assertEquals(200f to 150f, initialScroll.scrollContentWidth to initialScroll.scrollContentHeight)

        // Child row 7 changes text only (same geometry): scroll container slot stays untouched.
        val textOnly = showcase(TestScene(frameId = 2))
        textOnly.set(textOnly.table(NvTables.Text.KEY, NvTables.Text.WORDS), 7, NvTables.Text.TEXT, "Row updated")
        textOnly.dirty = intArrayOf(7)
        capture(textOnly, res, state)
        assertSame(initialScroll, state.at(0x1000006), "content-only child edit keeps scroll slot unchanged")

        // Child row 7 grows taller via `moved`: scroll container precomputed extent updates.
        val taller = showcase(TestScene(frameId = 3))
        taller.node(7, 6, 10f, 170f, 260f, 240f)
        taller.dirty = intArrayOf()
        taller.moved = intArrayOf(7)
        capture(taller, res, state)
        val grown = state.at(0x1000006)
        assertEquals(260f to 240f, grown.scrollContentWidth to grown.scrollContentHeight)
    }

    @Test
    fun customResourceKindIsNotAnImage() {
        assertFalse(customResKind == Key64.ZERO)
    }

    @Immutable
    private data class DualResSnapshot(
        val primaryByte: Byte,
        val secondaryByte: Byte,
        override val resourceId: Int,
        override val secondaryResourceId: Int,
        val inheritedColor: Int,
        val childCount: Int,
    ) : NvComponentSnapshot

    @Test
    fun secondaryResourceWatchesTypographyAndWatchesChildrenInvalidateCleanOwners() {
        val dualKey = Key64.of("nv.test.dual_watcher")
        val f1 = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)
        val f2 = FieldSpec(1, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)
        val comp = object : NvComposePaintComponent {
            override val tableKey: Key64 = dualKey
            override val watchesTypography: Boolean = true
            override val watchesChildren: Boolean = true
            override fun capture(
                scene: SceneReader,
                table: TableReader,
                nodeIndex: Int,
                resources: NvResourceLookup,
                prev: NvComponentSnapshot?,
                reusable: (Int) -> Boolean,
            ): NvComponentSnapshot {
                val r = scene.rowOf(table, nodeIndex)
                val r1 = table.u32(r, f1)
                val r2 = table.u32(r, f2)
                val b1 = resources.resource(r1)?.bytes?.duplicate()?.get() ?: 0
                val b2 = resources.resource(r2)?.bytes?.duplicate()?.get() ?: 0
                val color = SceneSemantics.resolveInheritedColor(scene, scene.findTable(NvTables.Typography.KEY), nodeIndex)
                return DualResSnapshot(b1, b2, r1, r2, color, scene.childCount(nodeIndex))
            }
            override fun createPainter(): NvComposeComponentPainter = object : NvComposeComponentPainter {
                override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) = Unit
            }
        }
        val reg = NvComposeComponentRegistry().register(comp)
        var resA: Byte = 1
        var resB: Byte = 10
        val lookup = NvResourceLookup { id ->
            when (id) {
                10 -> NvResource(customResKind, ByteBuffer.wrap(byteArrayOf(resA)))
                20 -> NvResource(customResKind, ByteBuffer.wrap(byteArrayOf(resB)))
                else -> null
            }
        }

        fun frame(frameId: Long, color: Int, dirtyTypo: Boolean = false, childDirty: Boolean = false): TestScene {
            val s = TestScene(frameId = frameId, epoch = 1)
                .node(2, 1, 0f, 0f, 40f, 40f)
                .node(3, 2, 0f, 0f, 10f, 10f)
            val typo = s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
                .set(1, NvTables.Typography.COLOR, color)
            if (dirtyTypo) typo.dirtyOwners(s.id(1))
            val dt = s.table(dualKey, 2)
                .set(2, f1, 10)
                .set(2, f2, 20)
            s.primary(2, dt.let { 1 })
            if (frameId > 1) s.dirty = if (childDirty) intArrayOf(3) else intArrayOf()
            return s
        }

        val state = capture(frame(1, 0xFF112233.toInt()), lookup, components = reg)
        val snap1 = state.at(0x1000002).component as DualResSnapshot
        assertEquals(1.toByte(), snap1.primaryByte)
        assertEquals(10.toByte(), snap1.secondaryByte)
        assertEquals(0xFF112233.toInt(), snap1.inheritedColor)

        // Dirty secondary resource 20 alone re-captures clean node 2.
        resB = 25
        capture(frame(2, 0xFF112233.toInt()).also { it.dirtyResources.add(20) }, lookup, state, reg)
        assertEquals(25.toByte(), (state.at(0x1000002).component as DualResSnapshot).secondaryByte)

        // Ancestor Typography dirty alone re-captures clean node 2.
        capture(frame(3, 0xFF445566.toInt(), dirtyTypo = true), lookup, state, reg)
        assertEquals(0xFF445566.toInt(), (state.at(0x1000002).component as DualResSnapshot).inheritedColor)

        // Child-only dirty = {3} re-captures parent node 2.
        resA = 9
        capture(frame(4, 0xFF445566.toInt(), childDirty = true), lookup, state, reg)
        assertEquals(9.toByte(), (state.at(0x1000002).component as DualResSnapshot).primaryByte)
    }

    @Test
    fun capturesFontVariationsAndWideSolidAndRebuildsCleanUsersOnDirtyResources() {
        var fv = FontSettings.of(
            intArrayOf(FontSettings.TAG_WGHT, FontSettings.TAG_OPSZ),
            floatArrayOf(650f, 24f),
        )
        var bg = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.DISPLAY_P3, 1f, 0f, 0f, 1f)
        val lookup = NvResourceLookup { id ->
            when (id) {
                31 -> NvResource(FontSettings.VARIATIONS_KIND, ByteBuffer.wrap(fv.encode()))
                32 -> NvResource(BackgroundFill.KIND, ByteBuffer.wrap(bg.encode()))
                else -> null
            }
        }

        fun frame(frameId: Long, resetChild: Boolean = true, dirtyRes: Int = 0): TestScene {
            val s = TestScene(frameId = frameId, epoch = 1)
                .node(2, 1, 0f, 0f, 200f, 100f)
                .node(3, 2, 0f, 0f, 100f, 30f)
                .node(4, 2, 0f, 30f, 100f, 30f)
            val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            s.set(vis, 2, NvTables.Visual.BACKGROUND_FILL, 32)
            val typo = s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            s.set(typo, 2, NvTables.Typography.FONT_VARIATIONS, 31)
            if (resetChild) s.set(typo, 4, NvTables.Typography.FONT_VARIATIONS, 0)
            val txt = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            s.set(txt, 3, NvTables.Text.TEXT, "Inherited").set(txt, 4, NvTables.Text.TEXT, "Reset")
            if (frameId > 1) s.dirty = IntArray(0)
            if (dirtyRes != 0) s.dirtyResources.add(dirtyRes)
            return s
        }

        val state = capture(frame(1), lookup)
        val boxNode = state.at(0x1000002)
        val inheritedNode = state.at(0x1000003)
        val resetNode = state.at(0x1000004)
        assertEquals(bg, boxNode.box.backgroundFill)
        assertEquals(fv, inheritedNode.textStyle.fontVariations)
        assertNull(resetNode.textStyle.fontVariations)

        // FontVariation.Settings is attached to Compose TextStyle's FontFamily.
        val composeStyle = inheritedNode.textStyle.toCompose(Density(1f))
        assertTrue(composeStyle.fontFamily is FontListFontFamily)
        val varSettings = composeFontVariationSettings(inheritedNode.textStyle.fontVariations)!!
        assertEquals(2, varSettings.settings.size)
        assertEquals("opsz", varSettings.settings[0].axisName)
        assertEquals("wght", varSettings.settings[1].axisName)

        // In-place dirty resource 31 rebuilds clean node 3 via state.users reverse index!
        fv = FontSettings.of(intArrayOf(FontSettings.TAG_WGHT), floatArrayOf(825f))
        capture(frame(2, dirtyRes = 31), lookup, state)
        assertEquals(fv, state.at(0x1000003).textStyle.fontVariations)
        assertNull(state.at(0x1000004).textStyle.fontVariations)

        // In-place dirty resource 32 rebuilds clean node 2 via state.users reverse index!
        bg = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.REC2020, 0.2f, 0.9f, 0.3f, 0.5f)
        capture(frame(3, dirtyRes = 32), lookup, state)
        assertEquals(bg, state.at(0x1000002).box.backgroundFill)
    }

    @Test
    fun rewritingAMaskOrFilterInPlaceRebuildsItsCleanUsersAndTheRoot() {
        var centre = 0.25f
        val lookup = NvResourceLookup { id -> if (id == 41) NvResource(NvMaskImageView.KIND, radialMask(cx = centre)) else null }
        fun frame(id: Long, dirty: Boolean) = TestScene(frameId = id).node(2, 1, 0f, 0f, 40f, 40f).also {
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            it.set(vis, 1, NvTables.Visual.MASK_IMAGE, 41).set(vis, 2, NvTables.Visual.MASK_IMAGE, 41)
            if (dirty) { it.dirty = IntArray(0); it.dirtyResources.add(41) }
        }
        val state = NvSceneState()
        capture(frame(1, dirty = false), lookup, state)
        assertEquals(0.25f, state.at(0x1000002).box.maskImage!!.cx)
        centre = 0.75f
        capture(frame(2, dirty = true), lookup, state)
        assertEquals(0.75f, state.at(0x1000002).box.maskImage!!.cx, "node")
        assertEquals(0.75f, state.rootBox.maskImage!!.cx, "root")
    }

    @Test
    fun capturesColorSchemeFactAndResetsOnClear() {
        val state = NvSceneState()
        assertEquals(NvRuntimeAbi.COLOR_SCHEME_NONE, state.colorScheme)

        val dark = TestScene(frameId = 1L).colorScheme(NvRuntimeAbi.COLOR_SCHEME_DARK)
        capture(dark, NvResourceLookup.EMPTY, state)
        assertEquals(NvRuntimeAbi.COLOR_SCHEME_DARK, state.colorScheme)

        val light = TestScene(frameId = 2L).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT)
        capture(light, NvResourceLookup.EMPTY, state)
        assertEquals(NvRuntimeAbi.COLOR_SCHEME_LIGHT, state.colorScheme)

        state.clear()
        assertEquals(NvRuntimeAbi.COLOR_SCHEME_NONE, state.colorScheme)
    }
}
