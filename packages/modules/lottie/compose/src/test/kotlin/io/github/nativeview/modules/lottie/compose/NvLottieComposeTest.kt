package io.github.nativeview.modules.lottie.compose

import androidx.compose.foundation.layout.size
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.hybrid.LottieDirectConstants
import io.github.nativeview.modules.lottie.LottiePlayback
import io.github.nativeview.modules.lottie.LottieProps
import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy
import io.github.nativeview.modules.lottie.generated.NvLottiePolicy
import io.github.nativeview.modules.lottie.generated.NvLottieTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvLottieComposeTest {
    @get:Rule
    val composeRule = createComposeRule()

    private fun buildSolidAssetBytes(
        w: Float = 100f,
        h: Float = 100f,
        fps: Float = 60f,
        ip: Float = 0f,
        op: Float = 12f,
    ): ByteArray {
        val total = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS +
            NvLottieFormatPolicy.LOTTIE_COMP_WORDS +
            NvLottieFormatPolicy.LOTTIE_LAYER_WORDS
        val words = IntArray(total)
        words[0] = NvLottieFormatPolicy.LOTTIE_ASSET_MAGIC
        words[1] = NvLottieFormatPolicy.LOTTIE_ASSET_VERSION
        words[2] = 0x0BADF00D
        words[3] = 0
        words[4] = java.lang.Float.floatToRawIntBits(w)
        words[5] = java.lang.Float.floatToRawIntBits(h)
        words[6] = java.lang.Float.floatToRawIntBits(fps)
        words[7] = java.lang.Float.floatToRawIntBits(ip)
        words[8] = java.lang.Float.floatToRawIntBits(op)
        words[9] = 1
        words[15] = 1
        val cb = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS
        words[cb] = 0
        words[cb + 1] = 1
        val lb = cb + NvLottieFormatPolicy.LOTTIE_COMP_WORDS
        words[lb] = NvLottieFormatPolicy.LOTTIE_LAYER_SOLID
        words[lb + 1] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX
        words[lb + 2] = java.lang.Float.floatToRawIntBits(ip)
        words[lb + 3] = java.lang.Float.floatToRawIntBits(op)
        words[lb + 4] = java.lang.Float.floatToRawIntBits(0f)
        words[lb + 5] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX
        words[lb + 6] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX
        words[lb + 7] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX
        words[lb + 8] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX
        words[lb + 9] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX
        words[lb + 11] = 0xFF33AA55.toInt()
        words[lb + 12] = java.lang.Float.floatToRawIntBits(w)
        words[lb + 13] = java.lang.Float.floatToRawIntBits(h)
        words[lb + 14] = java.lang.Float.floatToRawIntBits(1f)
        words[lb + 16] = NvLottieFormatPolicy.LOTTIE_MATTE_NONE
        words[lb + 17] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX

        val buf = ByteBuffer.allocate(total * 4).order(ByteOrder.LITTLE_ENDIAN)
        for (word in words) buf.putInt(word)
        return buf.array()
    }

    /** Builds a full NVLT v2 asset with marker, color.primary slot, linear & radial gradients, dashes, and alpha matte. */
    private fun buildRichV2AssetBytes(): ByteArray {
        val none = NvLottieFormatPolicy.LOTTIE_NONE_INDEX
        val floats = ArrayList<Int>()
        fun f(vararg vs: Float): Int {
            val start = floats.size
            for (v in vs) floats.add(java.lang.Float.floatToRawIntBits(v))
            return start
        }
        val tracks = ArrayList<IntArray>()
        fun tr(vararg vs: Float, slotIdx: Int = none): Int {
            val idx = tracks.size
            tracks.add(intArrayOf(vs.size, f(*vs), 0, slotIdx))
            return idx
        }
        val pos = tr(50f, 50f)
        val sz = tr(60f, 60f)
        val rad = tr(4f)
        val op = tr(100f)
        val white = tr(1f, 1f, 1f)
        val slotColor = tr(0f, 0f, 0f, slotIdx = 0)
        val sw = tr(4f)
        val gStart = tr(20f, 50f)
        val gEnd = tr(80f, 50f)
        val hlLen = tr(50f)
        val hlAng = tr(45f)
        val dashLen = tr(8f)

        val gradFloats = f(0f, 1f, 0f, 0f, 1f, 1f, 0f, 0f, 1f, 1f)
        val style = 1 or (1 shl 4) or (40 shl 8)
        val shapes = listOf(
            // Layer 0 (matte source): rect + fill
            intArrayOf(NvLottieFormatPolicy.LOTTIE_SHAPE_RECT, pos, sz, rad, none, none, none, none, 0, 0, 1, 0),
            intArrayOf(NvLottieFormatPolicy.LOTTIE_SHAPE_FILL, white, op, none, none, none, none, none, 0, 0, 1, 0),
            // Layer 1 (matted content): rect + off-center radial grad fill + dashed linear grad stroke + slot fill
            intArrayOf(NvLottieFormatPolicy.LOTTIE_SHAPE_RECT, pos, sz, rad, none, none, none, none, 0, 0, 1, 0),
            intArrayOf(NvLottieFormatPolicy.LOTTIE_SHAPE_GRADIENT_FILL, gStart, gEnd, op, hlLen, hlAng, none, none, 0, NvLottieFormatPolicy.LOTTIE_GRADIENT_RADIAL, 1, 0),
            intArrayOf(NvLottieFormatPolicy.LOTTIE_SHAPE_GRADIENT_STROKE, gStart, gEnd, op, sw, none, none, none, 0, 0, style, 1 shl 8),
            intArrayOf(NvLottieFormatPolicy.LOTTIE_SHAPE_FILL, slotColor, op, none, none, none, none, none, 0, 0, 1, 0),
        )
        val layers = listOf(
            intArrayOf(
                NvLottieFormatPolicy.LOTTIE_LAYER_SHAPE, none,
                java.lang.Float.floatToRawIntBits(0f), java.lang.Float.floatToRawIntBits(60f), java.lang.Float.floatToRawIntBits(0f),
                none, none, none, none, op,
                0, 2, 0, 0, java.lang.Float.floatToRawIntBits(1f),
                NvLottieFormatPolicy.LOTTIE_LAYER_FLAG_MATTE_SOURCE,
                NvLottieFormatPolicy.LOTTIE_MATTE_NONE, none,
            ),
            intArrayOf(
                NvLottieFormatPolicy.LOTTIE_LAYER_SHAPE, none,
                java.lang.Float.floatToRawIntBits(0f), java.lang.Float.floatToRawIntBits(60f), java.lang.Float.floatToRawIntBits(0f),
                none, none, none, none, op,
                2, 4, 0, 0, java.lang.Float.floatToRawIntBits(1f),
                0, NvLottieFormatPolicy.LOTTIE_MATTE_ALPHA, 0,
            ),
        )

        val markerKey = Key64.of("short_seg").value()
        val slotKey = Key64.of("color.primary").value()
        val total = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS +
            NvLottieFormatPolicy.LOTTIE_COMP_WORDS +
            layers.size * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS +
            shapes.size * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS +
            tracks.size * NvLottieFormatPolicy.LOTTIE_TRACK_WORDS +
            NvLottieFormatPolicy.LOTTIE_MARKER_WORDS +
            NvLottieFormatPolicy.LOTTIE_SLOT_WORDS +
            NvLottieFormatPolicy.LOTTIE_GRADIENT_WORDS +
            NvLottieFormatPolicy.LOTTIE_DASH_WORDS +
            floats.size
        val out = IntArray(total)
        var p = 0
        out[p++] = NvLottieFormatPolicy.LOTTIE_ASSET_MAGIC
        out[p++] = NvLottieFormatPolicy.LOTTIE_ASSET_VERSION
        out[p++] = 0x55AA3311
        out[p++] = 0
        out[p++] = java.lang.Float.floatToRawIntBits(100f)
        out[p++] = java.lang.Float.floatToRawIntBits(100f)
        out[p++] = java.lang.Float.floatToRawIntBits(60f)
        out[p++] = java.lang.Float.floatToRawIntBits(0f)
        out[p++] = java.lang.Float.floatToRawIntBits(60f)
        out[p++] = layers.size
        out[p++] = shapes.size
        out[p++] = tracks.size
        out[p++] = 0 // kfs
        out[p++] = 0 // pathKfs
        out[p++] = floats.size
        out[p++] = 1 // comps
        out[p++] = 1 // markers
        out[p++] = 1 // slots
        out[p++] = 1 // gradients
        out[p++] = 1 // dashes
        // comp 0
        out[p++] = 0; out[p++] = layers.size
        for (l in layers) { System.arraycopy(l, 0, out, p, l.size); p += l.size }
        for (s in shapes) { System.arraycopy(s, 0, out, p, s.size); p += s.size }
        for (t in tracks) { System.arraycopy(t, 0, out, p, t.size); p += t.size }
        // marker "short_seg" [10, 16] (duration 6 frames = 100ms at 60fps)
        out[p++] = markerKey.toInt()
        out[p++] = (markerKey ushr 32).toInt()
        out[p++] = java.lang.Float.floatToRawIntBits(10f)
        out[p++] = java.lang.Float.floatToRawIntBits(6f)
        // slot "color.primary"
        out[p++] = slotKey.toInt()
        out[p++] = (slotKey ushr 32).toInt()
        out[p++] = NvLottieFormatPolicy.LOTTIE_SLOT_COLOR
        out[p++] = white
        // gradient 0
        out[p++] = 2; out[p++] = gradFloats; out[p++] = 0; out[p++] = 0
        // dash 0
        out[p++] = NvLottieFormatPolicy.LOTTIE_DASH_LENGTH; out[p++] = dashLen
        for (fv in floats) out[p++] = fv

        val buf = ByteBuffer.allocate(total * 4).order(ByteOrder.LITTLE_ENDIAN)
        for (word in out) buf.putInt(word)
        return buf.array()
    }

    @Test
    fun standaloneNvLottieAssetBytesFiresOnCompleteWithoutSceneHost() {
        val asset = buildSolidAssetBytes(op = 12f)
        var completions = 0
        composeRule.mainClock.autoAdvance = false

        composeRule.setContent {
            NvLottie(
                assetBytes = asset,
                modifier = Modifier.size(100.dp),
                playing = true,
                loopMode = NvLottieTables.Values.LottieLoopMode.ONCE,
                onComplete = { completions++ },
            )
        }

        repeat(30) {
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
        }
        assertEquals(1, completions)
    }

    @Test
    fun standaloneNvLottieV2RendersGradientsDashesMattesSlotsTintMarkerAndRtl() {
        val asset = buildRichV2AssetBytes()
        val range = findLottieMarker(asset, "short_seg")
        assertNotNull(range)
        assertEquals(10f, range!![0], 1e-4f)
        assertEquals(16f, range[1], 1e-4f)

        val slots = LottiePlayback.SlotOverridesBuilder()
            .withColor("color.primary", Rgba.pack(255, 128, 0, 255))
            .buildBytes()
        var completions = 0
        composeRule.mainClock.autoAdvance = false

        composeRule.setContent {
            CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Rtl) {
                NvLottie(
                    assetBytes = asset,
                    modifier = Modifier.size(100.dp),
                    playing = true,
                    loopMode = NvLottieTables.Values.LottieLoopMode.ONCE,
                    mirrorDirectional = true,
                    tint = Color.Cyan,
                    slotOverrides = slots,
                    marker = "short_seg",
                    onComplete = { completions++ },
                )
            }
        }

        // short_seg is 6 frames (100ms), so 15 frames (240ms) completes it once without crashing on matte/gradient/dash draw.
        repeat(15) {
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
        }
        assertEquals("marker segment must complete after 6 frames", 1, completions)
    }

    @Test
    fun standaloneNvLottiePropsOverloadHonorsScrubAndReducedMotion() {
        val asset = buildSolidAssetBytes(op = 20f)
        var completions = 0
        var props by mutableStateOf(
            LottieProps(
                true,
                NvLottieTables.Values.LottieLoopMode.ONCE,
                NvLottieTables.Values.LottieFit.COVER,
                0,
                1f,
                0.5f,
                -1f,
                -1f,
                -1f,
                0,
            ),
        )
        composeRule.mainClock.autoAdvance = false

        composeRule.setContent {
            NvLottie(
                assetBytes = asset,
                props = props,
                modifier = Modifier.size(80.dp),
                onComplete = { completions++ },
            )
        }

        repeat(10) {
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
        }
        assertEquals("scrubbed animation must stay idle at 0 Hz", 0, completions)

        props = LottieProps(
            true,
            NvLottieTables.Values.LottieLoopMode.ONCE,
            NvLottieTables.Values.LottieFit.CONTAIN,
            NvLottiePolicy.LOTTIE_FLAG_REDUCED_MOTION,
            1f,
            -1f,
            0f,
            20f,
            10f,
            0,
        )
        repeat(10) {
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
        }
        assertEquals("reduced-motion animation must stay idle at 0 Hz", 0, completions)
    }

    @Test
    fun standaloneNvLottieJsonOverloadCompilesViaLottieClientAndRemembers() {
        val asset = buildSolidAssetBytes(op = 12f)
        var parseCalls = 0
        val prevTransport = NvServiceRegistry.defaultTransport()
        NvServiceRegistry.setDefaultTransport(object : NvTransport {
            override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
                if (serviceId != LottieDirectConstants.SERVICE_ID) {
                    throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
                }
                return when (methodId) {
                    LottieDirectConstants.METHOD_PARSE_JSON -> {
                        parseCalls++
                        asset
                    }
                    else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
                }
            }

            override fun invokeAsync(
                serviceId: Int,
                methodId: Int,
                request: ByteArray,
                onComplete: NvTransport.Completion,
            ): NvTransport.CancelHandle {
                onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
                return NvTransport.CancelHandle {}
            }

            override fun subscribeEvents(
                serviceId: Int,
                listener: NvTransport.EventListener,
            ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
        })

        try {
            var json by mutableStateOf("""{"v":"5.9.0","fr":60,"ip":0,"op":12,"w":100,"h":100,"layers":[]}""")
            var playing by mutableStateOf(false)
            composeRule.mainClock.autoAdvance = false

            composeRule.setContent {
                NvLottie(
                    json = json,
                    modifier = Modifier.size(80.dp),
                    playing = playing,
                )
            }
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
            assertEquals("initial composition compiles JSON once", 1, parseCalls)

            playing = true
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
            assertEquals("recomposition with unchanged JSON must not recompile", 1, parseCalls)

            json = """{"v":"5.9.0","fr":30,"ip":0,"op":12,"w":100,"h":100,"layers":[]}"""
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
            assertEquals("changing JSON must recompile via LottieClient", 2, parseCalls)
        } finally {
            NvServiceRegistry.setDefaultTransport(prevTransport)
        }
    }

    @Test
    fun sceneAdapterCapturesAndReusesWordsAndSlotsWithTypographyAndRtl() {
        val comp = NvLottieComposeComponent()
        assertTrue(comp.watchesTypography)
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val asset = buildRichV2AssetBytes()
        val slots = LottiePlayback.SlotOverridesBuilder()
            .withColor("color.primary", Rgba.pack(10, 20, 30, 255))
            .buildBytes()
        var assetReads = 0
        var slotReads = 0
        val lookup = { id: Int ->
            when (id) {
                10 -> {
                    assetReads++
                    NvResource(NvLottieTables.Lottie.ASSET_RESOURCE_KIND, ByteBuffer.wrap(asset))
                }
                20 -> {
                    slotReads++
                    NvResource(NvLottieTables.Lottie.SLOTS_RESOURCE_KIND, ByteBuffer.wrap(slots))
                }
                else -> null
            }
        }
        val tintRgba = Rgba.pack(220, 40, 80, 255)
        val typoRgba = Rgba.pack(15, 200, 120, 255)

        fun makeScene(frameId: Long, speed: Float): TestScene {
            val s = TestScene(capacity = 8, frameId = frameId, epoch = 1)
            val typo = s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            val tbl = s.table(NvLottieTables.Lottie.KEY, NvLottieTables.Lottie.WORDS)
            s.node(2, 1, 0f, 0f, 100f, 100f)
            s.layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
            s.set(typo, 1, NvTables.Typography.COLOR, typoRgba)
            tbl.set(2, NvLottieTables.Lottie.ASSET, 10)
                .set(2, NvLottieTables.Lottie.SLOTS, 20)
                .set(2, NvLottieTables.Lottie.TINT, tintRgba)
                .set(2, NvLottieTables.Lottie.PLAYING, 1)
                .set(2, NvLottieTables.Lottie.LOOP_MODE, NvLottieTables.Values.LottieLoopMode.LOOP)
                .set(2, NvLottieTables.Lottie.FIT, NvLottieTables.Values.LottieFit.CONTAIN)
                .set(2, NvLottieTables.Lottie.LOTTIE_FLAGS,
                    NvLottiePolicy.LOTTIE_FLAG_MIRROR_DIRECTIONAL or NvLottiePolicy.LOTTIE_FLAG_INHERIT_TEXT_COLOR)
                .set(2, NvLottieTables.Lottie.SPEED, java.lang.Float.floatToRawIntBits(speed))
                .set(2, NvLottieTables.Lottie.PROGRESS, java.lang.Float.floatToRawIntBits(-1f))
                .set(2, NvLottieTables.Lottie.START_FRAME, java.lang.Float.floatToRawIntBits(-1f))
                .set(2, NvLottieTables.Lottie.END_FRAME, java.lang.Float.floatToRawIntBits(-1f))
                .set(2, NvLottieTables.Lottie.REDUCED_MOTION_FRAME, java.lang.Float.floatToRawIntBits(-1f))
            s.primary(2, 1)
            return s
        }

        val f1 = makeScene(1L, 1f)
        NvSceneCapture.capture(f1.reader(), lookup, state, registry)
        val node1 = state[f1.id(2)]
        assertNotNull(node1)
        assertEquals(NvRuntimeAbi.LAYOUT_DIR_RTL, node1!!.layoutDirection)
        assertEquals(typoRgba, node1.textStyle.color)
        val snap1 = node1.component as? NvLottieSnapshot
        assertNotNull(snap1)
        assertNotNull(snap1!!.words)
        assertNotNull(snap1.slotWords)
        assertTrue(snap1.props.hasTint)
        assertEquals(tintRgba, snap1.props.tintRgba)
        assertTrue(snap1.props.isMirrorDirectional())
        assertTrue(snap1.props.isInheritTextColor())
        assertEquals(1, assetReads)
        assertEquals(1, slotReads)

        val f2 = makeScene(2L, 2f).also { it.dirty = intArrayOf(2) }
        NvSceneCapture.capture(f2.reader(), lookup, state, registry)
        val snap2 = state[f2.id(2)]?.component as? NvLottieSnapshot
        assertNotNull(snap2)
        assertEquals("prop-only update must not re-read asset", 1, assetReads)
        assertEquals("prop-only update must not re-read slots", 1, slotReads)
        assertSame(snap1.words, snap2!!.words)
        assertSame(snap1.slotWords, snap2.slotWords)
        assertEquals(2f, snap2.props.speed, 1e-4f)
    }
}
