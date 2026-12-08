package io.github.nativeview.tv.showcase

import android.view.KeyEvent
import android.view.View
import io.github.nativeview.tv.NvTvOverscanInsets
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private fun keyDown(
        activity: ShowcaseActivity,
        keyCode: Int,
        repeatCount: Int = 0,
        eventTimeMs: Long = 1000L,
    ): Boolean {
        val ev = KeyEvent(eventTimeMs, eventTimeMs, KeyEvent.ACTION_DOWN, keyCode, repeatCount)
        return activity.onKeyDown(keyCode, ev)
    }

    private fun findByDesc(activity: ShowcaseActivity, desc: String): View {
        val matches = ArrayList<View>()
        activity.window.decorView.findViewsWithText(matches, desc, View.FIND_VIEWS_WITH_CONTENT_DESCRIPTION)
        assertTrue("Expected view with contentDescription='$desc'", matches.isNotEmpty())
        return matches[0]
    }

    @Test
    fun hardwareDpadNavigatesShelvesRemembersColumnAndVerifiesNv0vWire() {
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java).setup().get()
        assertEquals(101, activity.model.focusedTile.nodeId)

        assertTrue(keyDown(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 100))
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 300))
        assertEquals(0, activity.model.activeShelf)
        assertEquals(2, activity.model.activeColumn)
        assertEquals(103, activity.model.focusedTile.nodeId)
        assertTrue("Expected non-empty NV0V v2 wire payload", activity.model.lastWireBytes >= 78)

        // Move down to shelf 1 (starts at remembered col 0), then back up restores col 2.
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_DPAD_DOWN, eventTimeMs = 500))
        assertEquals(1, activity.model.activeShelf)
        assertEquals(0, activity.model.activeColumn)
        assertEquals(201, activity.model.focusedTile.nodeId)

        assertTrue(keyDown(activity, KeyEvent.KEYCODE_DPAD_UP, eventTimeMs = 700))
        assertEquals(0, activity.model.activeShelf)
        assertEquals(2, activity.model.activeColumn)
        assertEquals(103, activity.model.focusedTile.nodeId)
    }

    @Test
    fun selectOpensModalTrapGamepadBAndBackRestoreOpenerFocus() {
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java).setup().get()
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 100))
        assertEquals(102, activity.model.focusedTile.nodeId)

        assertTrue(keyDown(activity, KeyEvent.KEYCODE_DPAD_CENTER, eventTimeMs = 200))
        assertTrue(activity.model.modalOpen)
        val modalPanel = findByDesc(activity, ShowcaseActivity.TAG_MODAL_PANEL)
        assertEquals(View.VISIBLE, modalPanel.visibility)

        // D-Pad cycles within modal focus trap and toggles watchlist via Gamepad A.
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 300))
        assertEquals(1, activity.model.modalButtonIndex)
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_BUTTON_A, eventTimeMs = 400))
        assertTrue(102 in activity.model.bookmarkedNodeIds)

        // Gamepad B dismisses modal trap and restores focus to opener tile 102.
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_BUTTON_B, eventTimeMs = 500))
        assertFalse(activity.model.modalOpen)
        assertEquals(View.GONE, modalPanel.visibility)
        assertEquals(102, activity.model.focusedTile.nodeId)
    }

    @Test
    fun repeatThrottleMediaPlayPauseMenuAndRecreationWork() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // Rapid repeat within 100ms throttle window is dropped cleanly by NvTvInputBridge.
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_DPAD_RIGHT, repeatCount = 0, eventTimeMs = 1000))
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_DPAD_RIGHT, repeatCount = 1, eventTimeMs = 1050))
        assertEquals(1, activity.model.activeColumn)
        assertEquals(1, activity.model.throttledCount)

        // Play/Pause and Menu toggle state.
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, eventTimeMs = 1200))
        assertTrue(activity.model.isPlaying)
        assertTrue(keyDown(activity, KeyEvent.KEYCODE_MENU, eventTimeMs = 1400))
        assertFalse(activity.model.showOverscanGuides)

        val std = NvTvOverscanInsets.STANDARD_1080P
        assertEquals(48f, std.leftDp, 0.01f)
        assertEquals(27f, std.topDp, 0.01f)

        val recreated = controller.recreate()
        assertEquals(1, recreated.get().model.activeColumn)
        assertTrue(recreated.get().model.isPlaying)
        assertFalse(recreated.get().model.showOverscanGuides)
    }
}
