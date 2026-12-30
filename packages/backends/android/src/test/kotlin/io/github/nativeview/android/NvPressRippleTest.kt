package io.github.nativeview.android

import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Verifies Android press {@link RippleDrawable} mask clipping to {@code border_radius} (RN #58945)
 * and {@code pointer_events: none} native fallback touch skipping (RN #59524).
 */
class NvPressRippleTest : RendererTestBase() {
    @Test
    fun pressRippleMaskMatchesBorderRadiusUpdatesInPlaceAndClearsOnNonPressable() {
        val density = 2f
        val hostRoot = FrameLayout(context)
        val r = NvSceneRenderer(context, hostRoot, density)
        val s1 = TestScene(capacity = 5, frameId = 1L)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 10f, 10f, 120f, 44f)
            .node(3, 1, 10f, 70f, 120f, 44f)
        val vis1 = s1.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter1 = s1.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s1.set(vis1, 2, NvTables.Visual.BORDER_RADIUS, 14f)
            .set(vis1, 2, NvTables.Visual.BACKGROUND, 0xFF336699.toInt())
            .setEvents(inter1, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            .set(vis1, 3, NvTables.Visual.BORDER_RADIUS, 12f)
        r.apply(s1.reader(), host)

        val btn = r.viewOf(s1.id(2))!!
        val plain = r.viewOf(s1.id(3))!!
        assertNull("non-pressable box must not attach press ripple", plain.foreground)

        val ripple = btn.foreground as? RippleDrawable
        assertNotNull("pressable box attaches foreground RippleDrawable", ripple)
        val mask = ripple!!.findDrawableByLayerId(android.R.id.mask) as? GradientDrawable
        assertNotNull("press ripple must have a GradientDrawable mask layer", mask)
        assertEquals("mask cornerRadius matches border_radius * density", 28f, mask!!.cornerRadius, 0.01f)

        // Steady-state re-apply reuses the exact same RippleDrawable and mask instances (0 allocs).
        val s2 = TestScene(capacity = 5, frameId = 2L)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 10f, 10f, 120f, 44f)
            .node(3, 1, 10f, 70f, 120f, 44f)
        val vis2 = s2.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter2 = s2.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s2.set(vis2, 2, NvTables.Visual.BORDER_RADIUS, 14f)
            .set(vis2, 2, NvTables.Visual.BACKGROUND, 0xFF336699.toInt())
            .setEvents(inter2, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            .set(vis2, 3, NvTables.Visual.BORDER_RADIUS, 12f)
        s2.dirty = intArrayOf(2)
        r.apply(s2.reader(), host)
        assertSame("reuses RippleDrawable in steady state", ripple, btn.foreground)
        assertSame("reuses mask GradientDrawable in steady state", mask, ripple.findDrawableByLayerId(android.R.id.mask))

        // Dynamic border_radius change updates mask radius in place (24dp * 2 = 48px, then 0px).
        val s3 = TestScene(capacity = 5, frameId = 3L)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 10f, 10f, 120f, 44f)
            .node(3, 1, 10f, 70f, 120f, 44f)
        val vis3 = s3.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter3 = s3.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s3.set(vis3, 2, NvTables.Visual.BORDER_RADIUS, 24f)
            .set(vis3, 2, NvTables.Visual.BACKGROUND, 0xFF336699.toInt())
            .setEvents(inter3, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        s3.dirty = intArrayOf(2)
        r.apply(s3.reader(), host)
        assertSame(ripple, btn.foreground)
        assertEquals(48f, mask.cornerRadius, 0.01f)

        val s4 = TestScene(capacity = 5, frameId = 4L)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 10f, 10f, 120f, 44f)
            .node(3, 1, 10f, 70f, 120f, 44f)
        val inter4 = s4.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s4.setEvents(inter4, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        s4.dirty = intArrayOf(2)
        r.apply(s4.reader(), host)
        assertEquals("removing Visual resets ripple mask to square 0px", 0f, mask.cornerRadius, 0.01f)

        // Removing PRESS listener detaches foreground RippleDrawable cleanly.
        val s5 = TestScene(capacity = 5, frameId = 5L)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 10f, 10f, 120f, 44f)
            .node(3, 1, 10f, 70f, 120f, 44f)
        s5.dirty = intArrayOf(2)
        r.apply(s5.reader(), host)
        assertNull("clearing pressable detaches foreground ripple", btn.foreground)
    }

    @Test
    fun clearingFocusOutlineOnBackgroundlessPressableBoxPreservesDrawableRipple() {
        val s1 = TestScene(capacity = 4, frameId = 1L)
            .node(1, 0, 0f, 0f, 200f, 100f)
            .node(2, 1, 10f, 10f, 120f, 44f)
        val vis1 = s1.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter1 = s1.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s1.set(vis1, 2, NvTables.Visual.OUTLINE_COLOR, 0xFF3366FF.toInt())
            .set(vis1, 2, NvTables.Visual.OUTLINE_WIDTH, 2f)
            .setEvents(inter1, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        apply(s1)

        val btn = view(s1, 2)
        assertNull("box has no background drawable", btn.background)
        assertTrue("box has foreground RippleDrawable", btn.foreground is RippleDrawable)
        assertFalse("box must draw foreground ripple & outline", btn.willNotDraw())

        // Clearing focus outline on frame 2 must NOT re-set willNotDraw(true) while RippleDrawable is attached.
        val s2 = TestScene(capacity = 4, frameId = 2L)
            .node(1, 0, 0f, 0f, 200f, 100f)
            .node(2, 1, 10f, 10f, 120f, 44f)
        val inter2 = s2.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s2.setEvents(inter2, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        s2.dirty = intArrayOf(2)
        apply(s2)

        assertNull("background stays null", btn.background)
        assertTrue("foreground RippleDrawable remains attached", btn.foreground is RippleDrawable)
        assertFalse("clearing outline must keep willNotDraw == false for foreground ripple", btn.willNotDraw())
    }

    /** A tapped box keeps the focus. Its styles show that if they want to, so the ripple is over with the press. */
    @Test
    fun rippleShowsThePressAndNeitherFocusNorHover() {
        val s = TestScene(capacity = 4, frameId = 1L)
            .node(1, 0, 0f, 0f, 200f, 100f)
            .node(2, 1, 0f, 0f, 120f, 44f)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.setEvents(inter, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        apply(s)

        // A bitmap shows neither the wave of a press nor the tint, which fades in: the graphics processor draws them.
        val ripple = view(s, 2).foreground as RippleDrawable
        fun <T> of(name: String): T {
            val field = RippleDrawable::class.java.getDeclaredField(name).apply { isAccessible = true }
            @Suppress("UNCHECKED_CAST")
            return field.get(ripple) as T
        }
        fun shown(vararg states: Int): Pair<Boolean, Float> {
            ripple.state = intArrayOf(android.R.attr.state_window_focused, *states)
            return Pair(of("mRippleActive"), of("mTargetBackgroundOpacity"))
        }

        val enabled = android.R.attr.state_enabled
        val pressed = android.R.attr.state_pressed
        val focused = android.R.attr.state_focused
        val hovered = android.R.attr.state_hovered
        val nothing = Pair(false, 0f)
        val wave = Pair(true, 0f)
        assertEquals(nothing, shown(enabled))
        assertEquals("the focus stays after a tap", nothing, shown(enabled, focused))
        assertEquals(nothing, shown(enabled, hovered))
        assertEquals(nothing, shown(enabled, focused, hovered))
        assertEquals("a press shows", wave, shown(enabled, pressed))
        assertEquals("also on a box with the focus and a pointer", wave, shown(enabled, focused, hovered, pressed))
        assertEquals("and is over with the press", nothing, shown(enabled, focused, hovered))
        assertEquals("nobody presses what is disabled", nothing, shown(pressed))
        // With a keyboard, Android marks the focus itself unless a drawable says that it does.
        assertFalse(ripple.hasFocusStateSpecified())
    }

    @Test
    fun disabledAncestorSuppressesPressRipple() {
        val s = TestScene(capacity = 5, frameId = 1L)
            .node(1, 0, 0f, 0f, 200f, 100f)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 10f, 10f, 120f, 44f)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(inter, 2, NvTables.Interaction.DISABLED, 1)
            .setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        apply(s)

        assertNull("disabled ancestor must suppress press ripple on pressable descendant", view(s, 3).foreground)
    }

    @Test
    fun visibleChildInsideVisibilityHiddenParentAndTextPointerEventsNone() {
        val s = TestScene(capacity = 6, frameId = 1L)
            .node(1, 0, 0f, 0f, 200f, 100f)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 100f, 0f, 100f, 100f)
            .node(4, 1, 0f, 0f, 80f, 40f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        val txt = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(vis, 2, NvTables.Visual.VISIBILITY, NvTables.Values.Visibility.HIDDEN)
            .setEvents(inter, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            .set(vis, 3, NvTables.Visual.VISIBILITY, NvTables.Values.Visibility.VISIBLE)
            .setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            .set(txt, 4, NvTables.Text.TEXT, "NoTouch")
            .set(inter, 4, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
            .setEvents(inter, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        apply(s)

        val hiddenParent = view(s, 2)
        val visibleChild = view(s, 3)
        val textNone = view(s, 4)
        assertEquals(View.INVISIBLE, hiddenParent.visibility)
        assertEquals(View.VISIBLE, visibleChild.visibility)
        hiddenParent.measure(
            View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY),
        )
        hiddenParent.layout(0, 0, 200, 100)
        visibleChild.layout(100, 0, 200, 100)
        textNone.layout(0, 0, 80, 40)

        val hitHiddenParent = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 25f, 50f, 0)
        assertFalse("visibility: hidden parent skips self touch", hiddenParent.dispatchTouchEvent(hitHiddenParent))
        hitHiddenParent.recycle()

        val hitVisibleChild = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 150f, 50f, 0)
        assertTrue("visibility: visible child inside visibility: hidden parent receives touch", hiddenParent.dispatchTouchEvent(hitVisibleChild))
        hitVisibleChild.recycle()

        val hitTextNone = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 20f, 20f, 0)
        assertFalse("pointer_events: none NvTextView skips touch", textNone.dispatchTouchEvent(hitTextNone))
        hitTextNone.recycle()
    }

    @Test
    fun pointerEventsNoneSkipsSelfTouchWhileAllowingAutoChild() {
        val s = TestScene(capacity = 6, frameId = 1L)
            .node(1, 0, 0f, 0f, 200f, 100f)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 100f, 0f, 100f, 100f)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(inter, 2, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
            .setEvents(inter, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            .set(inter, 3, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.AUTO)
            .setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        apply(s)

        val parentBox = view(s, 2)
        val childBox = view(s, 3)
        parentBox.measure(
            View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY),
        )
        parentBox.layout(0, 0, 200, 100)
        childBox.layout(100, 0, 200, 100)

        // Left half (x=25) hits pointer_events: none parent -> must NOT consume touch.
        val downNone = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 25f, 50f, 0)
        assertFalse("pointer_events: none container skips self touch", parentBox.dispatchTouchEvent(downNone))
        downNone.recycle()

        // Right half (x=150) hits pointer_events: auto child -> child consumes touch.
        val downAuto = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 150f, 50f, 0)
        assertTrue("pointer_events: auto child still handles touch", parentBox.dispatchTouchEvent(downAuto))
        downAuto.recycle()
    }
}
