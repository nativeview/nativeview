package io.github.nativeview.nativecomponent.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.TextView
import io.github.nativeview.host.BinWriter
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.modules.nativecomponent.NvNativeComponentSupport
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import kotlin.math.roundToInt

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MainActivityTest {
    private fun captureStagePixels(activity: MainActivity, w: Int = 360, h: Int = 248): IntArray {
        val stage = activity.stageContainer
        stage.measure(
            View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
        )
        stage.layout(0, 0, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        try {
            stage.draw(Canvas(bmp))
            val pixels = IntArray(w * h)
            bmp.getPixels(pixels, 0, w, 0, 0, w, h)
            return pixels
        } finally {
            bmp.recycle()
        }
    }

    private fun countDifferingPixels(a: IntArray, b: IntArray): Int {
        assertEquals(a.size, b.size)
        var diff = 0
        for (i in a.indices) {
            if (a[i] != b[i]) diff++
        }
        return diff
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun activityMountsRatingCardAndPlaceholderHandlesEventsUpdatesInPlaceAndTearsDownCleanly() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()

        // 1. Launch mounts both registered RatingCard and unregistered LegacyUnregisteredBanner placeholder.
        val card = checkNotNull(activity.stageHost.ratingCardView()) { "RatingCardView must mount" }
        val banner = checkNotNull(activity.stageHost.bannerView() as? TextView) {
            "LegacyUnregisteredBanner must mount shared placeholder TextView"
        }

        assertEquals(2, activity.stageHost.component.liveViews())
        assertEquals(1, activity.stageHost.factory.createdCount)
        assertEquals(1, activity.stageHost.factory.liveCount)
        assertEquals(0, card.updateCount)

        // Verify decoded NvBinValue initial props on RatingCardView.
        assertEquals("Release Readiness", card.titleView.text.toString())
        assertEquals("3/5", card.scoreView.text.toString())
        assertEquals("detailed", card.variantBadge.text.toString())
        assertEquals("interactive", card.modeBadge.text.toString())
        assertEquals(View.VISIBLE, card.detailView.visibility)
        assertEquals(5, card.starButtons.size)
        assertEquals(NvNativeComponentSupport.argb(AccentPreset.Amber.rgba), card.accentArgb)

        // Verify unregistered placeholder view contract.
        assertEquals(
            NvNativeComponentSupport.label(UNREGISTERED_BANNER_COMPONENT),
            banner.text.toString(),
        )
        assertEquals(NvNativeComponentSupport.strokeArgb(), banner.currentTextColor)
        assertNull(activity.stageHost.component.childContainer(banner))
        assertSame(card, activity.stageHost.component.childContainer(card))

        // Render stage natively and verify non-uniform multi-color pixels in both card and placeholder bands.
        val initialPixels = captureStagePixels(activity)
        val topColors = HashSet<Int>()
        for (y in 0 until 170) {
            for (x in 0 until 360) topColors.add(initialPixels[y * 360 + x])
        }
        val bottomColors = HashSet<Int>()
        for (y in 180 until 248) {
            for (x in 0 until 360) bottomColors.add(initialPixels[y * 360 + x])
        }
        assertTrue("RatingCard region must paint distinct pixels (found ${topColors.size})", topColors.size >= 4)
        assertTrue(
            "LegacyUnregisteredBanner placeholder region must paint distinct pixels (found ${bottomColors.size})",
            bottomColors.size >= 3,
        )

        // 2. Tapping star 5 inside RatingCard emits onRate with decoded NvBinValue payload and updates in place.
        assertTrue(card.starButtons[4].performClick())
        assertSame("onRate roundtrip must update RatingCardView in place", card, activity.stageHost.ratingCardView())
        assertEquals(1, activity.stageHost.factory.createdCount)
        assertEquals(1, card.updateCount)
        assertEquals(5, activity.state.rating)
        assertEquals(1, activity.state.rateEventCount)
        assertEquals("5/5", card.scoreView.text.toString())
        assertTrue(activity.telemetryText.text.toString().contains("onRate=1"))
        assertTrue(activity.telemetryText.text.toString().contains("rating=5, prev=3, source=$EVENT_SOURCE_ANDROID_VIEWS"))

        val rateRaw = activity.stageHost.recordedCustomEvents.single()
        assertEquals(StageHost.RATING_CARD_NODE_ID, rateRaw.nodeId)
        assertEquals(EVENT_ON_RATE, rateRaw.name)
        assertTrue(
            "custom native-component events must set EVENT_FLAG_NO_BUBBLE",
            (rateRaw.flags and NvAbi.EVENT_FLAG_NO_BUBBLE) != 0,
        )
        val decodedRate = ShowcaseCodec.decodeRateEvent(rateRaw.payload)
        assertEquals(RatingCardRateEvent(rating = 5, previousRating = 3, source = EVENT_SOURCE_ANDROID_VIEWS), decodedRate)

        val ratedPixels = captureStagePixels(activity)
        assertTrue(
            "changing rating from 3/5 to 5/5 must visually update rendered pixels",
            countDifferingPixels(initialPixels, ratedPixels) > 20,
        )

        // 3. Tapping Reset inside RatingCard emits onReset and resets rating to 0/5 in place.
        assertTrue(card.resetButton.performClick())
        assertSame("onReset roundtrip must preserve RatingCardView", card, activity.stageHost.ratingCardView())
        assertEquals(1, activity.stageHost.factory.createdCount)
        assertEquals(2, card.updateCount)
        assertEquals(0, activity.state.rating)
        assertEquals(1, activity.state.resetEventCount)
        assertEquals("0/5", card.scoreView.text.toString())
        assertTrue(activity.telemetryText.text.toString().contains("onReset=1"))

        val resetRaw = activity.stageHost.recordedCustomEvents.last()
        assertEquals(StageHost.RATING_CARD_NODE_ID, resetRaw.nodeId)
        assertEquals(EVENT_ON_RESET, resetRaw.name)
        assertEquals(0, resetRaw.payload.size)
        assertTrue((resetRaw.flags and NvAbi.EVENT_FLAG_NO_BUBBLE) != 0)

        // 4. Prop updates (variant, accentColor, title, interactive) mutate the existing view in place.
        val updatesBeforeProps = card.updateCount
        val initialResetBg = card.resetButton.background

        // Cycle variant: detailed -> compact.
        activity.variantButton.performClick()
        assertSame(card, activity.stageHost.ratingCardView())
        assertEquals(RatingCardProps.VARIANT_COMPACT, activity.state.variant)
        assertEquals("compact", card.variantBadge.text.toString())
        assertEquals(View.GONE, card.detailView.visibility)
        assertEquals(updatesBeforeProps + 1, card.updateCount)

        // Update accentColor: Amber -> Emerald -> Sky.
        val beforeAccentPixels = captureStagePixels(activity)
        activity.accentButtons[AccentPreset.Emerald]!!.performClick()
        assertSame(card, activity.stageHost.ratingCardView())
        assertEquals(AccentPreset.Emerald, activity.state.accent)
        assertEquals(NvNativeComponentSupport.argb(AccentPreset.Emerald.rgba), card.accentArgb)
        assertEquals(updatesBeforeProps + 2, card.updateCount)
        val emeraldPixels = captureStagePixels(activity)
        assertTrue(
            "switching accentColor to Emerald must visibly change rendered pixels",
            countDifferingPixels(beforeAccentPixels, emeraldPixels) > 20,
        )

        activity.cycleAccentButton.performClick()
        assertSame(card, activity.stageHost.ratingCardView())
        assertEquals(AccentPreset.Sky, activity.state.accent)
        assertEquals(NvNativeComponentSupport.argb(AccentPreset.Sky.rgba), card.accentArgb)

        // Cycle title.
        activity.titleButton.performClick()
        assertSame(card, activity.stageHost.ratingCardView())
        assertEquals("Audio Engine Latency", card.titleView.text.toString())

        // Toggle interactive -> false: disables buttons, lowers opacity to 0.55, suppresses events.
        activity.interactiveButton.performClick()
        assertSame(card, activity.stageHost.ratingCardView())
        assertFalse(activity.state.interactive)
        assertEquals(0.55, activity.state.highlightOpacity, 1e-6)
        assertEquals("readonly", card.modeBadge.text.toString())
        assertFalse(card.resetButton.isEnabled)
        assertTrue(card.starButtons.none { it.isEnabled })

        val eventCountWhileReadonly = activity.stageHost.recordedCustomEvents.size
        card.starButtons[2].callOnClick()
        card.resetButton.callOnClick()
        assertEquals("readonly mode must not emit onRate/onReset", eventCountWhileReadonly, activity.stageHost.recordedCustomEvents.size)

        // Toggle interactive -> true: re-enables interaction and emits onRate again.
        activity.interactiveButton.performClick()
        assertTrue(activity.state.interactive)
        assertEquals(1.0, activity.state.highlightOpacity, 1e-6)
        assertTrue(card.starButtons[3].performClick())
        assertEquals(4, activity.state.rating)
        assertEquals(2, activity.state.rateEventCount)
        assertSame("all prop updates must preserve single RatingCardView instance", card, activity.stageHost.ratingCardView())
        assertSame("render() must reuse stored resetButton background drawable", initialResetBg, card.resetButton.background)
        assertEquals(1, activity.stageHost.factory.createdCount)

        // 5. Stage resize updates node layout rects and view width cleanly without redundant prop updates.
        val density = activity.stageHost.density
        val updatesBeforeResize = card.updateCount
        activity.stageHost.apply(activity.state, 520f, 280f)
        val resizedScene = checkNotNull(activity.stageHost.lastScene)
        val cardIdx = resizedScene.resolve(StageHost.RATING_CARD_NODE_ID)
        assertEquals(496f, resizedScene.width(cardIdx), 0.5f)
        assertEquals((496f * density).roundToInt(), card.layoutParams.width)
        assertEquals("unchanged props across resize must not re-invoke factory.update", updatesBeforeResize, card.updateCount)

        // 6. Clean Activity destroy / tearDown releases factory views with zero leaked references.
        controller.destroy()
        assertTrue(activity.stageHost.isDisposed)
        assertEquals(0, activity.stageHost.component.liveViews())
        assertEquals(1, activity.stageHost.factory.releasedCount)
        assertEquals(0, activity.stageHost.factory.liveCount)
        assertTrue(card.isReleased)
        assertFalse(card.hasActiveEmitter)
        assertNull(activity.stageHost.lastScene)
        assertNull(activity.stageHost.ratingCardView())
        assertNull(activity.stageHost.bannerView())

        val eventsAfterDestroy = activity.stageHost.recordedCustomEvents.size
        card.starButtons[0].callOnClick()
        card.resetButton.callOnClick()
        assertEquals("post-destroy clicks must emit zero events", eventsAfterDestroy, activity.stageHost.recordedCustomEvents.size)
    }

    @Test
    fun codecRoundTripsValidatesFlatResourceFramingAndAppliesSpecDefaults() {
        val input = RatingCardProps(
            title = "Offline Sync Reliability",
            rating = 4,
            maxRating = 7,
            interactive = false,
            variant = RatingCardProps.VARIANT_COMPACT,
            accentColor = AccentPreset.Sky.rgba,
            highlightOpacity = 0.65,
        )
        val framed = ShowcaseCodec.encodeRatingCardPropsWords(input)
        val unwrapped = NvNativeComponentSupport.props(NativeComponent.PROPS_RESOURCE_KIND, ByteBuffer.wrap(framed))
        assertTrue("framed bytes must unwrap cleanly via NvNativeComponentSupport.props", unwrapped.isNotEmpty())
        assertEquals(input, ShowcaseCodec.decodeRatingCardProps(unwrapped))

        // Empty bytes yield spec defaults.
        assertEquals(RatingCardProps(), ShowcaseCodec.decodeRatingCardProps(ByteArray(0)))

        // Unknown keys are skipped cleanly, optional accentColor=null keeps default, and out-of-range values are clamped.
        val w = BinWriter(128)
        val m = w.beginMap(5)
        w.writeMapKey("unknownExtra")
        w.writeStr("ignored")
        w.writeMapKey("rating")
        w.writeI64(99L)
        w.writeMapKey("maxRating")
        w.writeI64(5L)
        w.writeMapKey("accentColor")
        w.writeNull()
        w.writeMapKey("highlightOpacity")
        w.writeF64(Double.NaN)
        w.end(m)
        val decoded = ShowcaseCodec.decodeRatingCardProps(w.toByteArray())
        assertNotNull(decoded)
        assertEquals(5, decoded.rating)
        assertEquals(5, decoded.maxRating)
        assertEquals(AccentPreset.Amber.rgba, decoded.accentColor)
        assertEquals(1.0, decoded.highlightOpacity, 1e-9)
    }
}
