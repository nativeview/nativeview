package io.github.nativeview.tv.showcase

import android.view.KeyEvent
import android.view.View
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import io.github.nativeview.tv.NvTvEventRingWire
import io.github.nativeview.tv.NvTvOverscanInsets
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private fun dispatchKey(
        activity: ShowcaseActivity,
        keyCode: Int,
        repeatCount: Int = 0,
        eventTimeMs: Long = 1000L,
        sendUp: Boolean = true,
    ): Boolean {
        val down = KeyEvent(eventTimeMs, eventTimeMs, KeyEvent.ACTION_DOWN, keyCode, repeatCount)
        val downHandled = activity.dispatchKeyEvent(down)
        if (sendUp) {
            val up = KeyEvent(eventTimeMs, eventTimeMs + 10L, KeyEvent.ACTION_UP, keyCode, 0)
            val upHandled = activity.dispatchKeyEvent(up)
            assertEquals(
                "ACTION_UP consumption should match ACTION_DOWN for keyCode=$keyCode",
                downHandled,
                upHandled,
            )
        }
        return downHandled
    }

    private fun findByDesc(activity: ShowcaseActivity, desc: String): View {
        val matches = ArrayList<View>()
        activity.window.decorView.findViewsWithText(matches, desc, View.FIND_VIEWS_WITH_CONTENT_DESCRIPTION)
        assertTrue("Expected view with contentDescription='$desc'", matches.isNotEmpty())
        return matches[0]
    }

    @Test
    fun hardwareDpadNavigatesShelvesRemembersColumnVerifiesNv0vWireAndReusesDrawables() {
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java).setup().get()
        assertEquals(101, activity.model.focusedTile.nodeId)
        assertEquals(0, activity.dp(0))

        // Verify touch-only controls and ScrollView are non-focusable so they cannot fight TV focus.
        val rootFrame = findByDesc(activity, ShowcaseActivity.TAG_ROOT_FRAME)
        val scrollView = rootFrame.parent as ScrollView
        assertFalse(scrollView.isFocusable)
        assertFalse(scrollView.isFocusableInTouchMode)

        val remoteRight = findByDesc(activity, "btn:Right")
        assertFalse(remoteRight.isFocusable)
        assertFalse(remoteRight.isFocusableInTouchMode)
        val remoteScroll = remoteRight.parent.parent as HorizontalScrollView
        assertFalse(remoteScroll.isFocusable)
        assertFalse(remoteScroll.isFocusableInTouchMode)

        val tile101 = findByDesc(activity, "tile:101")
        val initialTileBg = tile101.background

        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 100))
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 300))
        assertEquals(0, activity.model.activeShelf)
        assertEquals(2, activity.model.activeColumn)
        assertEquals(103, activity.model.focusedTile.nodeId)
        val minSingleEventBytes = NvTvEventRingWire.WIRE_HEADER_BYTES + NvTvEventRingWire.EVENT_RECORD_BYTES
        assertTrue(
            "Expected non-empty NV0V v2 wire payload (>= $minSingleEventBytes B)",
            activity.model.lastWireBytes >= minSingleEventBytes,
        )

        // Move down to shelf 1 (starts at remembered col 0), then back up restores col 2.
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_DOWN, eventTimeMs = 500))
        assertEquals(1, activity.model.activeShelf)
        assertEquals(0, activity.model.activeColumn)
        assertEquals(201, activity.model.focusedTile.nodeId)

        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_UP, eventTimeMs = 700))
        assertEquals(0, activity.model.activeShelf)
        assertEquals(2, activity.model.activeColumn)
        assertEquals(103, activity.model.focusedTile.nodeId)

        // Drawables are mutated in place rather than reallocated per keypress.
        assertSame(initialTileBg, tile101.background)
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_CENTER, eventTimeMs = 900))
        val modalBtn0 = findByDesc(activity, "modal_btn:play")
        val initialModalBtnBg = modalBtn0.background
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 1100))
        assertSame(initialModalBtnBg, modalBtn0.background)
    }

    @Test
    fun channelKeysNavigateShelvesAndAreIgnoredInModal() {
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java).setup().get()
        assertEquals(0, activity.model.activeShelf)

        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_CHANNEL_DOWN, eventTimeMs = 100))
        assertEquals(1, activity.model.activeShelf)
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_CHANNEL_DOWN, eventTimeMs = 300))
        assertEquals(2, activity.model.activeShelf)
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_CHANNEL_UP, eventTimeMs = 500))
        assertEquals(1, activity.model.activeShelf)

        // Open modal: channel keys must not change shelf underneath modal.
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_CENTER, eventTimeMs = 700))
        assertTrue(activity.model.modalOpen)
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_CHANNEL_DOWN, eventTimeMs = 900))
        assertEquals(1, activity.model.activeShelf)
        assertTrue(activity.model.modalOpen)
    }

    @Test
    fun selectOpensModalTrapTouchIsIsolatedAndModalButtonTapWorks() {
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java).setup().get()
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 100))
        assertEquals(102, activity.model.focusedTile.nodeId)

        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_CENTER, eventTimeMs = 200))
        assertTrue(activity.model.modalOpen)
        val modalPanel = findByDesc(activity, ShowcaseActivity.TAG_MODAL_PANEL)
        assertEquals(View.VISIBLE, modalPanel.visibility)

        // Background tile tap while modal is open must be ignored.
        findByDesc(activity, "tile:204").performClick()
        assertEquals(0, activity.model.activeShelf)
        assertEquals(1, activity.model.activeColumn)
        assertEquals(102, activity.model.focusedTile.nodeId)

        // Tapping a modal button focuses + activates it cleanly.
        findByDesc(activity, "modal_btn:bookmark").performClick()
        assertEquals(ModalButton.BOOKMARK.ordinal, activity.model.modalButtonIndex)
        assertTrue(102 in activity.model.bookmarkedNodeIds)

        // Tapping Close dismisses the modal and restores focus to opener tile 102.
        findByDesc(activity, "modal_btn:close").performClick()
        assertFalse(activity.model.modalOpen)
        assertEquals(View.GONE, modalPanel.visibility)
        assertEquals(102, activity.model.focusedTile.nodeId)

        // Gamepad A / B flow also works via dispatchKeyEvent.
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_CENTER, eventTimeMs = 300))
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 400))
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_BUTTON_A, eventTimeMs = 500))
        assertFalse(102 in activity.model.bookmarkedNodeIds)
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_BUTTON_B, eventTimeMs = 600))
        assertFalse(activity.model.modalOpen)
    }

    @Test
    fun backDismissesModalReturnsToRootPassesThroughAtRootAndSyncsPredictiveBack() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // At root (shelf=0, col=0, modal=false): predictive back is unregistered and model returns false.
        assertFalse(activity.model.shouldInterceptBack())
        assertFalse(activity.isBackCallbackRegistered)
        assertFalse(activity.model.handleKeyDown(KeyEvent.KEYCODE_BACK, timestampUs = 100_000L))
        assertTrue(activity.model.events.isEmpty())

        // Navigate away from root -> predictive back registers.
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_DOWN, eventTimeMs = 200))
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 350))
        assertEquals(1, activity.model.activeShelf)
        assertEquals(1, activity.model.activeColumn)
        assertTrue(activity.model.shouldInterceptBack())
        assertTrue(activity.isBackCallbackRegistered)

        // Open modal -> predictive back stays registered; invoking dispatcher callback closes modal first.
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_CENTER, eventTimeMs = 500))
        assertTrue(activity.model.modalOpen)
        assertTrue(activity.invokeRegisteredBackCallbackForTest())
        assertFalse(activity.model.modalOpen)
        assertEquals(1, activity.model.activeShelf)
        assertTrue(activity.isBackCallbackRegistered)

        // Second Back via hardware dispatchKeyEvent returns to root and unregisters predictive back.
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_BACK, eventTimeMs = 700))
        assertEquals(0, activity.model.activeShelf)
        assertEquals(0, activity.model.activeColumn)
        assertFalse(activity.model.shouldInterceptBack())
        assertFalse(activity.isBackCallbackRegistered)

        // Dispatching Back at root passes through to Activity (not intercepted by TvShowcaseModel).
        val eventsBeforeRootBack = activity.model.events.size
        val rootBackDown = KeyEvent(900L, 900L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK, 0)
        val rootBackUp = KeyEvent(900L, 910L, KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK, 0)
        activity.dispatchKeyEvent(rootBackDown)
        activity.dispatchKeyEvent(rootBackUp)
        assertEquals(eventsBeforeRootBack, activity.model.events.size)

        controller.destroy()
        assertFalse(activity.isBackCallbackRegistered)
    }

    @Test
    fun repeatThrottleMenuOverscanPaddingAndFullRecreationWork() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // Rapid repeat within 100ms throttle window is dropped cleanly by NvTvInputBridge.
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, repeatCount = 0, eventTimeMs = 1000, sendUp = false))
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, repeatCount = 1, eventTimeMs = 1050, sendUp = true))
        assertEquals(1, activity.model.activeColumn)
        assertEquals(1, activity.model.throttledCount)

        // Move to shelf 1, move to col 2 (node 203), bookmark it via modal, keep modal open.
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_DOWN, eventTimeMs = 1200))
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 1350))
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 1500))
        assertEquals(203, activity.model.focusedTile.nodeId)
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_CENTER, eventTimeMs = 1650))
        findByDesc(activity, "modal_btn:bookmark").performClick()
        assertTrue(203 in activity.model.bookmarkedNodeIds)

        // Play/Pause and Menu toggle real rootFrame overscan padding.
        val rootFrame = findByDesc(activity, ShowcaseActivity.TAG_ROOT_FRAME)
        val overscanLeftOn = rootFrame.paddingLeft
        val overscanTopOn = rootFrame.paddingTop
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, eventTimeMs = 1800))
        assertTrue(activity.model.isPlaying)
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_MENU, eventTimeMs = 2000))
        assertFalse(activity.model.showOverscanGuides)
        assertNotEquals(overscanLeftOn, rootFrame.paddingLeft)
        assertEquals(activity.dp(12), rootFrame.paddingLeft)
        assertEquals(activity.dp(12), rootFrame.paddingTop)
        assertEquals(activity.dp(12), rootFrame.paddingRight)
        assertEquals(activity.dp(12), rootFrame.paddingBottom)
        assertTrue(overscanTopOn >= activity.dp(12))

        val std = NvTvOverscanInsets.STANDARD_1080P
        assertEquals(48f, std.leftDp, 0.01f)
        assertEquals(27f, std.topDp, 0.01f)

        // Recreate preserves active position, non-active shelf rememberedColumn, bookmarks, and modalOpen.
        val recreated = controller.recreate().get()
        assertEquals(1, recreated.model.activeShelf)
        assertEquals(2, recreated.model.activeColumn)
        assertEquals(1, recreated.model.rememberedColumn[0])
        assertEquals(2, recreated.model.rememberedColumn[1])
        assertTrue(203 in recreated.model.bookmarkedNodeIds)
        assertTrue(recreated.model.modalOpen)
        assertEquals(ModalButton.BOOKMARK.ordinal, recreated.model.modalButtonIndex)
        assertTrue(recreated.model.isPlaying)
        assertFalse(recreated.model.showOverscanGuides)
        assertTrue(recreated.isBackCallbackRegistered)
    }

    @Test
    fun heldBackRepeatFromNonRootShelfStaysConsumedAndDoesNotExitActivity() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // Navigate away from root shelf to shelf 1, col 1.
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_DOWN, eventTimeMs = 100))
        assertTrue(dispatchKey(activity, KeyEvent.KEYCODE_DPAD_RIGHT, eventTimeMs = 250))
        assertEquals(1, activity.model.activeShelf)
        assertEquals(1, activity.model.activeColumn)

        // Press and hold KEYCODE_BACK: initial ACTION_DOWN (repeatCount = 0) returns to root.
        val backDownInitial = KeyEvent(400L, 400L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK, 0)
        assertTrue(activity.dispatchKeyEvent(backDownInitial))
        assertEquals(0, activity.model.activeShelf)
        assertEquals(0, activity.model.activeColumn)
        assertFalse(activity.isFinishing)
        val eventsAfterInitialBack = activity.model.events.size

        // Held repeat (repeatCount = 1) must stay consumed and NOT fall through to finish the Activity.
        val backDownRepeat = KeyEvent(400L, 600L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK, 1)
        assertTrue(activity.dispatchKeyEvent(backDownRepeat))
        assertFalse(activity.isFinishing)
        assertEquals(eventsAfterInitialBack, activity.model.events.size)

        // Matching ACTION_UP after held repeat is also consumed cleanly.
        val backUp = KeyEvent(400L, 700L, KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK, 0)
        assertTrue(activity.dispatchKeyEvent(backUp))
        assertFalse(activity.isFinishing)
        assertEquals(eventsAfterInitialBack, activity.model.events.size)

        controller.destroy()
    }
}
