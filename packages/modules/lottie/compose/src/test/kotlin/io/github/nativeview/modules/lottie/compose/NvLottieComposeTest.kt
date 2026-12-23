package io.github.nativeview.modules.lottie.compose

import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.LottieDirectConstants
import io.github.nativeview.modules.lottie.LottieProps
import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy
import io.github.nativeview.modules.lottie.generated.NvLottiePolicy
import io.github.nativeview.modules.lottie.generated.NvLottieTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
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

        val buf = ByteBuffer.allocate(total * 4).order(ByteOrder.LITTLE_ENDIAN)
        for (word in words) {
            buf.putInt(word)
        }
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

        // Advance 30 frames at 16ms (~480ms > 200ms animation duration).
        repeat(30) {
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
        }
        assertEquals(1, completions)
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

            // Recomposition with same JSON must reuse remembered compiled asset.
            playing = true
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
            assertEquals("recomposition with unchanged JSON must not recompile", 1, parseCalls)

            // Changing JSON recompiles via LottieClient.
            json = """{"v":"5.9.0","fr":30,"ip":0,"op":12,"w":100,"h":100,"layers":[]}"""
            composeRule.mainClock.advanceTimeByFrame()
            composeRule.waitForIdle()
            assertEquals("changing JSON must recompile via LottieClient", 2, parseCalls)
        } finally {
            NvServiceRegistry.setDefaultTransport(prevTransport)
        }
    }

    @Test
    fun sceneAdapterCapturesAndReusesWordsAcrossPropOnlyUpdates() {
        val comp = NvLottieComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val asset = buildSolidAssetBytes(op = 30f)
        var resourceReads = 0
        val lookup = { id: Int ->
            if (id == 10) {
                resourceReads++
                NvResource(NvLottieTables.Lottie.ASSET_RESOURCE_KIND, ByteBuffer.wrap(asset))
            } else {
                null
            }
        }

        fun makeScene(frameId: Long, speed: Float): TestScene {
            val s = TestScene(capacity = 8, frameId = frameId, epoch = 1)
            val tbl = s.table(NvLottieTables.Lottie.KEY, NvLottieTables.Lottie.WORDS)
            s.node(2, 1, 0f, 0f, 100f, 100f)
            tbl.set(2, NvLottieTables.Lottie.ASSET, 10)
                .set(2, NvLottieTables.Lottie.PLAYING, 1)
                .set(2, NvLottieTables.Lottie.LOOP_MODE, NvLottieTables.Values.LottieLoopMode.LOOP)
                .set(2, NvLottieTables.Lottie.FIT, NvLottieTables.Values.LottieFit.CONTAIN)
                .set(2, NvLottieTables.Lottie.SPEED, java.lang.Float.floatToRawIntBits(speed))
                .set(2, NvLottieTables.Lottie.PROGRESS, java.lang.Float.floatToRawIntBits(-1f))
                .set(2, NvLottieTables.Lottie.START_FRAME, java.lang.Float.floatToRawIntBits(-1f))
                .set(2, NvLottieTables.Lottie.END_FRAME, java.lang.Float.floatToRawIntBits(-1f))
                .set(2, NvLottieTables.Lottie.REDUCED_MOTION_FRAME, java.lang.Float.floatToRawIntBits(-1f))
            s.primary(2, 0)
            return s
        }

        val f1 = makeScene(1L, 1f)
        NvSceneCapture.capture(f1.reader(), lookup, state, registry)
        val snap1 = state[f1.id(2)]?.component as? NvLottieSnapshot
        assertNotNull(snap1)
        assertNotNull(snap1!!.words)
        assertEquals(1, resourceReads)

        val f2 = makeScene(2L, 2f).also { it.dirty = intArrayOf(2) }
        NvSceneCapture.capture(f2.reader(), lookup, state, registry)
        val snap2 = state[f2.id(2)]?.component as? NvLottieSnapshot
        assertNotNull(snap2)
        assertEquals("prop-only update must not re-read resource", 1, resourceReads)
        assertSame(snap1.words, snap2!!.words)
        assertEquals(2f, snap2.props.speed, 1e-4f)
    }
}
