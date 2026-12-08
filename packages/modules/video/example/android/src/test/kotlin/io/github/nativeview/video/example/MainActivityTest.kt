package io.github.nativeview.video.example

import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Looper
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NvVideoPolicy
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.video.SurfaceSizing
import io.github.nativeview.video.UriPolicy
import io.github.nativeview.video.VideoPlayerContainerView
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowMediaPlayer
import org.robolectric.shadows.util.DataSource
import java.time.Duration
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class MainActivityTest {

    private fun <T : View> MainActivity.findByTag(tag: String): T {
        @Suppress("UNCHECKED_CAST")
        return window.decorView.findViewWithTag<View>(tag) as T
    }

    @Test
    fun launchCapabilitiesSessionLifecycleAndOnDestroyTeardown() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        shadowOf(Looper.getMainLooper()).idle()

        // Policy summary exposes single-source NvVideoPolicy constants.
        val policyText = activity.findByTag<TextView>(MainActivity.TAG_POLICY_SUMMARY).text.toString()
        assertTrue(policyText.contains(NvVideoPolicy.VIDEO_MAX_URI_BYTES.toString()))
        assertTrue(policyText.contains(String.format(java.util.Locale.US, "%.4fx", UriPolicy.minPlaybackRate)))

        // Capabilities queried on startup.
        val caps = activity.controller.capabilities
        assertNotNull(caps)
        assertTrue(caps!!.supported)
        assertTrue(caps.supportsHardwareDecode)
        assertFalse(caps.supportsExternalTexture)
        assertTrue(caps.supportsRateControl)
        assertFalse(caps.supportsPip)

        // Active session mounted inside VideoPlayerContainerView in stage FrameLayout.
        val sid = activity.controller.activeSessionId
        assertTrue(sid > 0)
        assertEquals(1, activity.controller.host.sessionCount())
        val stage = activity.findByTag<FrameLayout>(MainActivity.TAG_VIDEO_STAGE)
        val playerView = activity.controller.activePlayerView
        assertNotNull(playerView)
        assertSame(playerView, stage.getChildAt(0))
        assertEquals(sid, playerView!!.boundSessionId)
        assertEquals(VideoPlaybackState.Ready, activity.controller.snapshot!!.state)
        assertEquals(OfflineMediaBackend.DEFAULT_DURATION_MS, activity.controller.snapshot!!.durationMs)
        assertEquals(OfflineMediaBackend.DEFAULT_VIDEO_WIDTH, activity.controller.snapshot!!.videoWidth)
        assertEquals(OfflineMediaBackend.DEFAULT_VIDEO_HEIGHT, activity.controller.snapshot!!.videoHeight)

        // Close session unbinds container and releases host session cleanly.
        activity.findByTag<Button>(MainActivity.TAG_BTN_CLOSE_SESSION).performClick()
        assertEquals(0, activity.controller.activeSessionId)
        assertEquals(0, activity.controller.host.sessionCount())
        assertEquals(0, playerView.boundSessionId)
        assertNull(activity.controller.snapshot)

        // Recreate session allocates a fresh ID and rebinds container.
        activity.findByTag<Button>(MainActivity.TAG_BTN_CREATE_SESSION).performClick()
        shadowOf(Looper.getMainLooper()).idle()
        val recreatedSid = activity.controller.activeSessionId
        assertTrue(recreatedSid > sid)
        assertEquals(1, activity.controller.host.sessionCount())
        assertEquals(recreatedSid, playerView.boundSessionId)

        // Capabilities button queries cleanly.
        val opsBefore = activity.controller.operationCount
        activity.findByTag<Button>(MainActivity.TAG_BTN_CAPABILITIES).performClick()
        assertTrue(activity.controller.operationCount > opsBefore)
        assertNull(activity.controller.lastError)

        // onDestroy tears down active session, detaches event sink, and clears onChanged.
        activityController.destroy()
        assertTrue(activity.controller.isShutdown)
        assertEquals(0, activity.controller.host.sessionCount())
        assertNull(activity.controller.eventSink.delegate)
        assertNull(activity.controller.onChanged)
        assertEquals(0, stage.childCount)
    }

    @Test
    fun playbackSeekRateVolumeMuteLoopResizeAndBoundsClampingWork() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            shadowOf(Looper.getMainLooper()).idle()
            val playerView = activity.controller.activePlayerView!!

            // Play, seek, and pause controls.
            activity.findByTag<Button>(MainActivity.TAG_BTN_PLAY).performClick()
            assertEquals(VideoPlaybackState.Playing, activity.controller.snapshot!!.state)
            assertNull(activity.controller.lastError)

            activity.findByTag<Button>(MainActivity.TAG_BTN_SEEK_DEMO).performClick()
            assertEquals(Presets.DEFAULT_SEEK_TARGET_MS, activity.controller.snapshot!!.positionMs)

            activity.findByTag<EditText>(MainActivity.TAG_INPUT_SEEK_MS).setText("42000")
            activity.findByTag<Button>(MainActivity.TAG_BTN_SEEK_CUSTOM).performClick()
            assertEquals(42_000L, activity.controller.snapshot!!.positionMs)

            activity.findByTag<Button>(MainActivity.TAG_BTN_PAUSE).performClick()
            assertEquals(VideoPlaybackState.Paused, activity.controller.snapshot!!.state)

            // Playback rate buttons (0.5x, 1.0x, 1.5x, 2.0x).
            activity.findByTag<Button>(MainActivity.TAG_BTN_PLAY).performClick()
            for (opt in Presets.rateOptions) {
                activity.findByTag<Button>("rate_${opt.tagKey}").performClick()
                assertEquals(opt.rate, activity.controller.snapshot!!.playbackRate, 1e-6f)
                assertEquals(opt.rate, activity.controller.latestOfflineBackend!!.appliedRate, 1e-6f)
                assertNull(activity.controller.lastError)
            }

            // Volume presets and mute / loop / background audio toggles.
            for (opt in Presets.volumeOptions) {
                activity.findByTag<Button>("volume_${opt.tagKey}").performClick()
                assertEquals(opt.volume, activity.controller.snapshot!!.volume, 1e-6f)
                assertEquals(opt.volume, activity.controller.latestOfflineBackend!!.leftVolume, 1e-6f)
            }

            activity.findByTag<Button>("volume_50").performClick()
            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_MUTED).isChecked = true
            assertTrue(activity.controller.snapshot!!.muted)
            assertEquals(0.0f, activity.controller.latestOfflineBackend!!.leftVolume, 1e-6f)
            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_MUTED).isChecked = false
            assertFalse(activity.controller.snapshot!!.muted)
            assertEquals(0.5f, activity.controller.latestOfflineBackend!!.leftVolume, 1e-6f)

            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_LOOPING).isChecked = true
            assertTrue(activity.controller.snapshot!!.looping)
            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_BG_AUDIO).isChecked = true
            assertTrue(activity.controller.snapshot!!.allowBackgroundAudio)

            // All VideoResizeMode options + SurfaceSizing bounded geometry on VideoPlayerContainerView.
            playerView.layout(0, 0, 400, 400)
            activity.findByTag<Button>("resize_contain").performClick()
            assertEquals(VideoResizeMode.CONTAIN, playerView.fitMode)
            assertEquals(MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT, activity.controller.latestOfflineBackend!!.scalingMode)
            assertEquals(
                SurfaceSizing.computeSurfaceSize(400, 400, 1920, 1080, VideoResizeMode.CONTAIN),
                playerView.surfaceView.width to playerView.surfaceView.height,
            )
            assertEquals(400, playerView.surfaceView.width)
            assertEquals(225, playerView.surfaceView.height)

            activity.findByTag<Button>("resize_cover").performClick()
            assertEquals(VideoResizeMode.COVER, playerView.fitMode)
            assertEquals(
                MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING,
                activity.controller.latestOfflineBackend!!.scalingMode,
            )
            assertEquals(400, playerView.surfaceView.width)
            assertEquals(400, playerView.surfaceView.height)

            activity.findByTag<Button>("resize_fill").performClick()
            assertEquals(VideoResizeMode.FILL, playerView.fitMode)
            assertEquals(MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT, activity.controller.latestOfflineBackend!!.scalingMode)
            assertEquals(400, playerView.surfaceView.width)
            assertEquals(400, playerView.surfaceView.height)

            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_CONTROLS).isChecked = false
            assertFalse(playerView.controlsEnabled)

            // Safe source presets (HTTPS HLS, file://, and Idle empty).
            activity.findByTag<Button>("preset_https_hls").performClick()
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals("https://cdn.nativeview.org/demo/live.m3u8", activity.controller.sourceUri)
            assertEquals(VideoPlaybackState.Ready, activity.controller.snapshot!!.state)

            activity.findByTag<Button>("preset_file_local").performClick()
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals("file:///tmp/nativeview-demo.mp4", activity.controller.sourceUri)
            assertEquals(VideoPlaybackState.Ready, activity.controller.snapshot!!.state)

            // Bounds clamping probes match single-source UriPolicy clamping.
            activity.findByTag<Button>("clamp_vol_low").performClick()
            assertEquals(0.0f, activity.controller.snapshot!!.volume, 1e-6f)
            assertNull(activity.controller.lastError)

            activity.findByTag<Button>("clamp_vol_high").performClick()
            assertEquals(1.0f, activity.controller.snapshot!!.volume, 1e-6f)
            assertNull(activity.controller.lastError)

            activity.findByTag<Button>("clamp_rate_low").performClick()
            assertEquals(UriPolicy.minPlaybackRate, activity.controller.snapshot!!.playbackRate, 1e-6f)
            assertNull(activity.controller.lastError)

            activity.findByTag<Button>("clamp_rate_high").performClick()
            assertEquals(UriPolicy.maxPlaybackRate, activity.controller.snapshot!!.playbackRate, 1e-6f)
            assertNull(activity.controller.lastError)

            // Invalid seek inputs (non-numeric and negative) fail explicitly with INVALID_ARG.
            val posBeforeInvalidSeek = activity.controller.snapshot!!.positionMs
            activity.findByTag<EditText>(MainActivity.TAG_INPUT_SEEK_MS).setText("not-a-number")
            activity.findByTag<Button>(MainActivity.TAG_BTN_SEEK_CUSTOM).performClick()
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity.controller.lastErrorStatus)
            assertTrue(activity.controller.lastError!!.contains("INVALID_ARG"))
            assertEquals(posBeforeInvalidSeek, activity.controller.snapshot!!.positionMs)

            activity.findByTag<EditText>(MainActivity.TAG_INPUT_SEEK_MS).setText("-500")
            activity.findByTag<Button>(MainActivity.TAG_BTN_SEEK_CUSTOM).performClick()
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity.controller.lastErrorStatus)
            assertTrue(activity.controller.lastError!!.contains("INVALID_ARG"))
            assertEquals(posBeforeInvalidSeek, activity.controller.snapshot!!.positionMs)

            // Empty source preset creates an Idle session.
            activity.findByTag<Button>("preset_empty_idle").performClick()
            assertEquals(VideoPlaybackState.Idle, activity.controller.snapshot!!.state)
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun eventSinkDeliversReadyStateChangedProgressEndedAndErrorCallbacks() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            shadowOf(Looper.getMainLooper()).idle()
            val backend = activity.controller.latestOfflineBackend!!

            // Initial Ready + StateChanged callbacks fired.
            val initialLog = activity.findByTag<TextView>(MainActivity.TAG_EVENT_LOG).text.toString()
            assertTrue(initialLog.contains("EVT: ready("))
            assertTrue(initialLog.contains("EVT: stateChanged("))

            // Playing triggers periodic Progress callbacks on the main looper.
            activity.findByTag<Button>(MainActivity.TAG_BTN_PLAY).performClick()
            backend.simulateAdvance(1_250L)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(Presets.DEFAULT_PROGRESS_INTERVAL_MS.toLong()))
            val logWithProgress = activity.findByTag<TextView>(MainActivity.TAG_EVENT_LOG).text.toString()
            assertTrue(logWithProgress.contains("EVT: progress("))
            assertEquals(1_250L, activity.controller.snapshot!!.positionMs)

            // Non-looping completion emits Ended and transitions to Ended.
            backend.simulateCompletion()
            assertEquals(VideoPlaybackState.Ended, activity.controller.snapshot!!.state)
            assertTrue(activity.findByTag<TextView>(MainActivity.TAG_EVENT_LOG).text.toString().contains("EVT: ended("))

            // Looping completion emits Ended and restarts Playing.
            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_LOOPING).isChecked = true
            activity.findByTag<Button>(MainActivity.TAG_BTN_PLAY).performClick()
            backend.simulateCompletion()
            assertEquals(VideoPlaybackState.Playing, activity.controller.snapshot!!.state)

            // Error callback transitions to Failed and records status code.
            backend.simulateError(MediaPlayer.MEDIA_ERROR_IO, -1004)
            assertEquals(VideoPlaybackState.Failed, activity.controller.snapshot!!.state)
            assertEquals(MediaPlayer.MEDIA_ERROR_IO, activity.controller.lastErrorStatus)
            assertTrue(activity.findByTag<TextView>(MainActivity.TAG_EVENT_LOG).text.toString().contains("EVT: error("))

            // Clear Log empties history cleanly.
            activity.findByTag<Button>(MainActivity.TAG_BTN_CLEAR_LOG).performClick()
            assertTrue(activity.controller.logEntries.isEmpty())
            assertEquals("No video events yet.", activity.findByTag<TextView>(MainActivity.TAG_EVENT_LOG).text.toString())
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun allPolicyProbesRejectWithInvalidArgWithActiveSessionAndWithSessionIdZero() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            shadowOf(Looper.getMainLooper()).idle()

            // Part 1: Active session (sessionId > 0) stays completely intact across every rejected probe.
            val stableSid = activity.controller.activeSessionId
            val stableSource = activity.controller.sourceUri
            assertTrue(stableSid > 0)
            assertEquals(1, activity.controller.host.sessionCount())

            for (probe in PolicyProbe.entries) {
                activity.findByTag<Button>("probe_${probe.tagKey}").performClick()
                assertEquals(
                    "active-session probe ${probe.name} must fail with ModStatus.INVALID_ARG",
                    WireCodec.ModStatus.INVALID_ARG.code,
                    activity.controller.lastErrorStatus,
                )
                assertNotNull("active-session probe ${probe.name} must record error", activity.controller.lastError)
                assertTrue(
                    "active-session probe ${probe.name} error must contain INVALID_ARG, got: ${activity.controller.lastError}",
                    activity.controller.lastError!!.contains("INVALID_ARG"),
                )
                assertEquals(stableSid, activity.controller.activeSessionId)
                assertEquals(1, activity.controller.host.sessionCount())
                assertEquals(stableSource, activity.controller.sourceUri)
            }

            // Part 2: Closed session (sessionId == 0) still rejects every probe with exact ModStatus.INVALID_ARG
            // without leaking any session.
            activity.findByTag<Button>(MainActivity.TAG_BTN_CLOSE_SESSION).performClick()
            assertEquals(0, activity.controller.activeSessionId)
            assertEquals(0, activity.controller.host.sessionCount())

            for (probe in PolicyProbe.entries) {
                activity.findByTag<Button>("probe_${probe.tagKey}").performClick()
                assertEquals(
                    "sessionId==0 probe ${probe.name} must fail with ModStatus.INVALID_ARG",
                    WireCodec.ModStatus.INVALID_ARG.code,
                    activity.controller.lastErrorStatus,
                )
                assertNotNull("sessionId==0 probe ${probe.name} must record error", activity.controller.lastError)
                assertTrue(
                    "sessionId==0 probe ${probe.name} error must contain INVALID_ARG, got: ${activity.controller.lastError}",
                    activity.controller.lastError!!.contains("INVALID_ARG"),
                )
                assertEquals(0, activity.controller.activeSessionId)
                assertEquals(0, activity.controller.host.sessionCount())
            }
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun realAndroidMediaBackendDriverWorksWithShadowMediaPlayer() {
        val context = RuntimeEnvironment.getApplication()
        val localUri = Uri.parse("file:///tmp/nativeview-demo.mp4")
        val ds = DataSource.toDataSource(context, localUri)
        ShadowMediaPlayer.addMediaInfo(ds, ShadowMediaPlayer.MediaInfo(/* duration= */ 20_000, /* preparationDelay= */ 0))

        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            // Switch to production AndroidMediaBackend driver.
            activity.findByTag<Button>("driver_mediaplayer").performClick()
            assertEquals(DriverMode.MediaPlayer, activity.controller.driverMode)
            assertEquals(VideoPlaybackState.Idle, activity.controller.snapshot!!.state)
            assertTrue(activity.controller.activePlayerView is VideoPlayerContainerView)

            // Apply file:// source backed by ShadowMediaPlayer.
            activity.findByTag<Button>("preset_file_local").performClick()
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals(VideoPlaybackState.Ready, activity.controller.snapshot!!.state)
            assertEquals(20_000L, activity.controller.snapshot!!.durationMs)

            activity.findByTag<Button>(MainActivity.TAG_BTN_PLAY).performClick()
            assertEquals(VideoPlaybackState.Playing, activity.controller.snapshot!!.state)

            activity.findByTag<EditText>(MainActivity.TAG_INPUT_SEEK_MS).setText("5000")
            activity.findByTag<Button>(MainActivity.TAG_BTN_SEEK_CUSTOM).performClick()
            assertEquals(5_000L, activity.controller.snapshot!!.positionMs)

            activity.findByTag<Button>(MainActivity.TAG_BTN_PAUSE).performClick()
            assertEquals(VideoPlaybackState.Paused, activity.controller.snapshot!!.state)
        } finally {
            activityController.destroy()
        }
        assertEquals(0, activity.controller.host.sessionCount())
    }

    @Test
    fun saveInstanceStatePreservesControlsAcrossActivityRecreation() {
        val firstController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val first = firstController.get()
        shadowOf(Looper.getMainLooper()).idle()

        first.findByTag<EditText>(MainActivity.TAG_INPUT_SOURCE).setText("https://cdn.nativeview.org/demo/saved.mp4")
        first.findByTag<Button>(MainActivity.TAG_BTN_SET_SOURCE).performClick()
        shadowOf(Looper.getMainLooper()).idle()
        first.findByTag<EditText>(MainActivity.TAG_INPUT_SEEK_MS).setText("30000")
        first.findByTag<Button>("resize_cover").performClick()
        first.findByTag<Button>("rate_1_5").performClick()
        first.findByTag<Button>("volume_50").performClick()
        first.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_MUTED).isChecked = true
        first.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_LOOPING).isChecked = true
        first.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_BG_AUDIO).isChecked = true
        first.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_CONTROLS).isChecked = false

        val savedState = Bundle()
        firstController.saveInstanceState(savedState)
        firstController.destroy()

        assertTrue(first.controller.isShutdown)
        assertEquals(0, first.controller.host.sessionCount())
        assertNull(first.controller.eventSink.delegate)
        assertNull(first.controller.onChanged)

        val secondController = Robolectric.buildActivity(MainActivity::class.java)
            .create(savedState)
            .start()
            .resume()
            .visible()
        val second = secondController.get()
        try {
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals(DriverMode.Offline, second.controller.driverMode)
            assertEquals("https://cdn.nativeview.org/demo/saved.mp4", second.controller.sourceUri)
            assertEquals(
                "https://cdn.nativeview.org/demo/saved.mp4",
                second.findByTag<EditText>(MainActivity.TAG_INPUT_SOURCE).text.toString(),
            )
            assertEquals("30000", second.findByTag<EditText>(MainActivity.TAG_INPUT_SEEK_MS).text.toString())
            assertEquals(VideoResizeMode.COVER, second.controller.resizeMode)
            assertEquals(1.5f, second.controller.playbackRate, 1e-6f)
            assertEquals(0.5f, second.controller.volume, 1e-6f)
            assertTrue(second.controller.muted)
            assertTrue(second.controller.looping)
            assertTrue(second.controller.allowBackgroundAudio)
            assertFalse(second.controller.controlsEnabled)
            assertTrue(second.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_MUTED).isChecked)
            assertTrue(second.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_LOOPING).isChecked)
            assertTrue(second.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_BG_AUDIO).isChecked)
            assertFalse(second.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_CONTROLS).isChecked)
            assertEquals(VideoResizeMode.COVER, second.controller.activePlayerView!!.fitMode)
            assertFalse(second.controller.activePlayerView!!.controlsEnabled)
        } finally {
            secondController.destroy()
        }
        assertEquals(0, second.controller.host.sessionCount())
    }

    @Test
    fun backgroundThreadEventSinkCallbacksMarshalOntoMainLooperSafely() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            shadowOf(Looper.getMainLooper()).idle()
            val sid = activity.controller.activeSessionId
            val sink = activity.controller.eventSink
            val backend = activity.controller.latestOfflineBackend!!
            val eventsBefore = activity.controller.eventCount
            val workerFailure = AtomicReference<Throwable?>(null)
            val latch = CountDownLatch(1)

            Thread {
                try {
                    sink.emitProgress(ShowcaseController.DEFAULT_SURFACE_TOKEN, sid, 4_321L, 90_000L, 45_000L)
                    backend.simulateError(MediaPlayer.MEDIA_ERROR_TIMED_OUT, -110)
                } catch (t: Throwable) {
                    workerFailure.set(t)
                } finally {
                    latch.countDown()
                }
            }.start()

            assertTrue(latch.await(2, TimeUnit.SECONDS))
            assertNull("Background callback must not throw", workerFailure.get())

            // Flush main looper so marshaled callbacks update controller state and UI views cleanly.
            shadowOf(Looper.getMainLooper()).idle()
            assertTrue(activity.controller.eventCount >= eventsBefore + 2)
            assertEquals(MediaPlayer.MEDIA_ERROR_TIMED_OUT, activity.controller.lastErrorStatus)
            val statusText = activity.findByTag<TextView>(MainActivity.TAG_STATUS_READOUT).text.toString()
            assertTrue(statusText.contains("EVENT(${MediaPlayer.MEDIA_ERROR_TIMED_OUT})"))
            val logText = activity.findByTag<TextView>(MainActivity.TAG_EVENT_LOG).text.toString()
            assertTrue(logText.contains("EVT: progress(#$sid, pos=4321/90000ms"))
            assertTrue(logText.contains("EVT: error(#$sid, code=${MediaPlayer.MEDIA_ERROR_TIMED_OUT}"))
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun driverSwitchAllocatesFreshEventSinkAndDetachesPreviousHostCleanly() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            shadowOf(Looper.getMainLooper()).idle()
            activity.findByTag<Button>(MainActivity.TAG_BTN_PLAY).performClick()
            val oldSink = activity.controller.eventSink
            val oldSessionId = activity.controller.activeSessionId

            activity.findByTag<Button>("driver_mediaplayer").performClick()
            val newSink = activity.controller.eventSink
            assertNotSame(oldSink, newSink)
            assertNull(oldSink.delegate)
            assertNotNull(newSink.delegate)

            // Late event delivered through the detached old sink must be completely ignored.
            val countAfterSwitch = activity.controller.eventCount
            oldSink.emitStateChanged(
                ShowcaseController.DEFAULT_SURFACE_TOKEN,
                oldSessionId,
                VideoPlaybackState.Paused,
            )
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals(countAfterSwitch, activity.controller.eventCount)
            assertEquals(VideoPlaybackState.Idle, activity.controller.snapshot!!.state)
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun recreatePreservesMediaPlayerIdleUnappliedInvalidDraftAndClosedSession() {
        // 1. MediaPlayer idle mode (empty active URI) stays idle on recreate.
        val mpController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val mpFirst = mpController.get()
        shadowOf(Looper.getMainLooper()).idle()
        mpFirst.findByTag<Button>("driver_mediaplayer").performClick()
        assertEquals(DriverMode.MediaPlayer, mpFirst.controller.driverMode)
        assertEquals("", mpFirst.controller.sourceUri)
        assertEquals(VideoPlaybackState.Idle, mpFirst.controller.snapshot!!.state)

        val mpRecreated = mpController.recreate()
        try {
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals(DriverMode.MediaPlayer, mpRecreated.get().controller.driverMode)
            assertEquals("", mpRecreated.get().controller.sourceUri)
            assertTrue(mpRecreated.get().controller.activeSessionId > 0)
            assertEquals(VideoPlaybackState.Idle, mpRecreated.get().controller.snapshot!!.state)
            assertNull(mpRecreated.get().controller.lastError)
        } finally {
            mpRecreated.destroy()
        }

        // 2. Unapplied invalid draft in sourceInput does not break active session recreation.
        val draftController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val draftFirst = draftController.get()
        shadowOf(Looper.getMainLooper()).idle()
        val validActiveUri = draftFirst.controller.sourceUri
        draftFirst.findByTag<EditText>(MainActivity.TAG_INPUT_SOURCE).setText("javascript:alert(1)")

        val draftRecreated = draftController.recreate()
        try {
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals(validActiveUri, draftRecreated.get().controller.sourceUri)
            assertEquals(
                "javascript:alert(1)",
                draftRecreated.get().findByTag<EditText>(MainActivity.TAG_INPUT_SOURCE).text.toString(),
            )
            assertTrue(draftRecreated.get().controller.activeSessionId > 0)
            assertNull(draftRecreated.get().controller.lastError)
            assertEquals(VideoPlaybackState.Ready, draftRecreated.get().controller.snapshot!!.state)
        } finally {
            draftRecreated.destroy()
        }

        // 3. Closed session stays closed across recreate.
        val closedController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val closedFirst = closedController.get()
        shadowOf(Looper.getMainLooper()).idle()
        closedFirst.findByTag<Button>(MainActivity.TAG_BTN_CLOSE_SESSION).performClick()
        assertEquals(0, closedFirst.controller.activeSessionId)

        val closedRecreated = closedController.recreate()
        try {
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals(0, closedRecreated.get().controller.activeSessionId)
            assertEquals(0, closedRecreated.get().controller.host.sessionCount())
            assertNull(closedRecreated.get().controller.snapshot)
        } finally {
            closedRecreated.destroy()
        }
    }
}
