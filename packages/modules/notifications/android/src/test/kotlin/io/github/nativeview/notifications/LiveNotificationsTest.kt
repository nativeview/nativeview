package io.github.nativeview.notifications

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.app.RemoteInput
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Bundle
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.LiveNotification
import io.github.nativeview.hybrid.LivePhase
import io.github.nativeview.hybrid.LiveProgress
import io.github.nativeview.hybrid.LiveProgressIcons
import io.github.nativeview.hybrid.LiveProgressMilestone
import io.github.nativeview.hybrid.LiveProgressSegment
import io.github.nativeview.hybrid.LiveSurfaceKind
import io.github.nativeview.hybrid.LiveTimer
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationActionKind
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class LiveNotificationsTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }

    private class RecordingApi36Adapter(var canPromote: Boolean = true) : NotificationLivePlatform.Api36Adapter {
        var progressCalls = 0
        var lastSegments: List<NotificationLivePlatform.ResolvedSegment> = emptyList()
        var lastPoints: List<NotificationLivePlatform.ResolvedPoint> = emptyList()
        var lastHasProgress = false
        var lastProgressValue = -1
        var lastIndeterminate = false
        var lastStyledByProgress: Boolean? = null
        var lastTrackerIcon: Icon? = null
        var lastStartIcon: Icon? = null
        var lastEndIcon: Icon? = null
        var lastShortCriticalText: String? = null

        override fun applyProgressStyle(
            builder: Notification.Builder,
            segments: List<NotificationLivePlatform.ResolvedSegment>,
            points: List<NotificationLivePlatform.ResolvedPoint>,
            hasProgress: Boolean,
            progressValue: Int,
            indeterminate: Boolean,
            styledByProgress: Boolean?,
            trackerIcon: Icon?,
            startIcon: Icon?,
            endIcon: Icon?,
        ) {
            progressCalls++
            lastSegments = segments
            lastPoints = points
            lastHasProgress = hasProgress
            lastProgressValue = progressValue
            lastIndeterminate = indeterminate
            lastStyledByProgress = styledByProgress
            lastTrackerIcon = trackerIcon
            lastStartIcon = startIcon
            lastEndIcon = endIcon
        }

        override fun applyShortCriticalText(builder: Notification.Builder, shortCriticalText: String) {
            lastShortCriticalText = shortCriticalText
        }

        override fun canPostPromotedNotifications(manager: NotificationManager): Boolean = canPromote
    }

    @Before
    fun setUp() {
        resetNotificationState(app)
        app.grantPostNotifications()
    }

    @After
    fun tearDown() = resetNotificationState(app)

    private fun writePng(file: File) {
        val bmp = Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888)
        file.parentFile?.mkdirs()
        FileOutputStream(file).use { out ->
            bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
        }
    }

    @Test
    fun capabilitiesReportLiveSurfaceAndPromotedStatus() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)

        // API 34 (pre-36): AndroidLiveUpdate surface, progress + timer supported, promoted false.
        val pre36 = host.capabilities(0L)
        assertEquals(LiveSurfaceKind.AndroidLiveUpdate, pre36.liveSurface)
        assertFalse(pre36.supportsLivePromoted)
        assertTrue(pre36.supportsLiveProgress)
        assertTrue(pre36.supportsLiveTimer)

        // API 36 with promotion granted vs denied.
        val adapter = RecordingApi36Adapter(canPromote = true)
        NotificationLivePlatform.setApi36AdapterForTest(adapter, 36)
        assertTrue(host.capabilities(0L).supportsLivePromoted)

        adapter.canPromote = false
        assertFalse(host.capabilities(0L).supportsLivePromoted)
        host.dispose()
    }

    @Test
    fun api36ProgressStyleSegmentsMilestonesIconsShortTextAndPromotedFlags() {
        val adapter = RecordingApi36Adapter(canPromote = true)
        NotificationLivePlatform.setApi36AdapterForTest(adapter, 36)

        val trackerFile = File(app.filesDir, "icons/tracker.png")
        writePng(trackerFile)
        val outsideFile = File(File(System.getProperty("java.io.tmpdir")!!), "nv-outside-icon.png")
        writePng(outsideFile)

        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val req = NotificationRequest(
            id = "delivery-42",
            title = "Order on the way",
            body = "Driver is 4 minutes away",
            subtitle = "Express",
            live = LiveNotification(
                phase = LivePhase.Active,
                rev = 1L,
                compactLabel = "4 min\u202E",
                kind = "delivery",
                progress = LiveProgress(
                    value = 0.65f,
                    accentRgba = 0x2563EBFF,
                    segments = listOf(
                        LiveProgressSegment(length = 60, colorRgba = 0x2563EBFF),
                        LiveProgressSegment(length = 40, colorRgba = 0xCBD5E1FF.toInt()),
                    ),
                    milestones = listOf(
                        LiveProgressMilestone(position = 0.25f, colorRgba = 0x10B981FF),
                        LiveProgressMilestone(position = 0.75f, colorRgba = null),
                    ),
                    fillByProgress = true,
                    icons = LiveProgressIcons(
                        tracker = "file://${trackerFile.absolutePath}",
                        start = "android.resource://${app.packageName}/drawable/ic_start",
                        end = "file://${outsideFile.absolutePath}", // outside app storage -> rejected
                    ),
                ),
            ),
        )
        host.scheduleOrShow(0L, req)

        val posted = app.posted("delivery-42")!!
        assertEquals(NotificationChannels.CHANNEL_LIVE, posted.channelId)
        val liveChannel = app.notificationManager().getNotificationChannel(NotificationChannels.CHANNEL_LIVE)!!
        assertEquals(NotificationManager.IMPORTANCE_DEFAULT, liveChannel.importance)

        assertTrue((posted.flags and Notification.FLAG_ONGOING_EVENT) != 0)
        assertFalse((posted.flags and Notification.FLAG_AUTO_CANCEL) != 0)
        assertFalse((posted.flags and Notification.FLAG_ONLY_ALERT_ONCE) != 0)
        assertFalse((posted.flags and Notification.FLAG_GROUP_SUMMARY) != 0)
        assertFalse(posted.extras.getBoolean(Notification.EXTRA_COLORIZED, false))
        assertTrue(posted.extras.getBoolean(NotificationLivePlatform.EXTRA_REQUEST_PROMOTED_ONGOING, false))
        assertEquals(1L, posted.extras.getLong(NotificationLivePlatform.EXTRA_LIVE_REV))
        assertEquals("delivery", posted.extras.getString(NotificationLivePlatform.EXTRA_LIVE_KIND))
        assertEquals(NotificationContent.packedRgbaToArgb(0x2563EBFF), posted.color)

        assertEquals(1, adapter.progressCalls)
        assertTrue(adapter.lastHasProgress)
        assertFalse(adapter.lastIndeterminate)
        assertEquals(65, adapter.lastProgressValue) // 0.65 * (60 + 40)
        assertEquals(2, adapter.lastSegments.size)
        assertEquals(60, adapter.lastSegments[0].length)
        assertEquals(NotificationContent.packedRgbaToArgb(0x2563EBFF), adapter.lastSegments[0].argbColor)
        assertEquals(2, adapter.lastPoints.size)
        assertEquals(25, adapter.lastPoints[0].position)
        assertEquals(NotificationContent.packedRgbaToArgb(0x10B981FF), adapter.lastPoints[0].argbColor)
        assertEquals(75, adapter.lastPoints[1].position)
        assertNull(adapter.lastPoints[1].argbColor)
        assertEquals(true, adapter.lastStyledByProgress)
        assertNotNull("app-confined file:// tracker icon resolves", adapter.lastTrackerIcon)
        assertNotNull("own-package android.resource:// start icon resolves", adapter.lastStartIcon)
        assertNull("outside-app file:// end icon rejected", adapter.lastEndIcon)
        assertEquals("4 min", adapter.lastShortCriticalText) // Bidi stripped

        // Foreign android.resource:// is rejected; indeterminate progress when value == null.
        host.scheduleOrShow(
            0L,
            req.copy(
                live = req.live!!.copy(
                    rev = 2L,
                    progress = LiveProgress(
                        value = null,
                        icons = LiveProgressIcons(start = "android.resource://com.evil.other/drawable/x"),
                    ),
                ),
            ),
        )
        val updated = app.posted("delivery-42")!!
        assertTrue("updates set FLAG_ONLY_ALERT_ONCE", (updated.flags and Notification.FLAG_ONLY_ALERT_ONCE) != 0)
        assertEquals(2, adapter.progressCalls)
        assertFalse(adapter.lastHasProgress)
        assertTrue(adapter.lastIndeterminate)
        assertNull(adapter.lastStartIcon)

        outsideFile.delete()
        host.dispose()
    }

    @Test
    fun api24To35FallbackUsesSetProgressAndTimerWithoutApi36Calls() {
        val adapter = RecordingApi36Adapter(canPromote = true)
        NotificationLivePlatform.setApi36AdapterForTest(adapter, 34)

        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val targetMs = 1_800_000_000_000L
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "timer-1",
                title = "Workout",
                body = "HIIT Interval",
                live = LiveNotification(
                    phase = LivePhase.Active,
                    rev = 1L,
                    compactLabel = "12:00",
                    progress = LiveProgress(value = 0.42f),
                    timer = LiveTimer(targetUnixMs = targetMs, countDown = true),
                ),
            ),
        )

        val posted = app.posted("timer-1")!!
        assertEquals(0, adapter.progressCalls)
        assertFalse(posted.extras.getBoolean(NotificationLivePlatform.EXTRA_REQUEST_PROMOTED_ONGOING, false))
        assertEquals(1000, posted.extras.getInt(Notification.EXTRA_PROGRESS_MAX))
        assertEquals(420, posted.extras.getInt(Notification.EXTRA_PROGRESS))
        assertFalse(posted.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE))
        assertEquals(targetMs, posted.`when`)
        assertTrue(posted.extras.getBoolean(Notification.EXTRA_SHOW_CHRONOMETER))
        assertTrue(posted.extras.getBoolean(Notification.EXTRA_CHRONOMETER_COUNT_DOWN))

        // Indeterminate fallback when LiveProgress.value == null.
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "timer-1",
                title = "Workout",
                body = "Syncing...",
                live = LiveNotification(
                    phase = LivePhase.Active,
                    rev = 2L,
                    progress = LiveProgress(value = null),
                    timer = LiveTimer(targetUnixMs = targetMs, countDown = false),
                ),
            ),
        )
        val updated = app.posted("timer-1")!!
        assertTrue(updated.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE))
        assertFalse(updated.extras.getBoolean(Notification.EXTRA_CHRONOMETER_COUNT_DOWN))
        host.dispose()
    }

    @Test
    fun monotonicRevAndPersistenceAcrossRestartAndReconciliation() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)

        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "ride-1",
                title = "Rev 5",
                body = "Pickup",
                live = LiveNotification(phase = LivePhase.Active, rev = 5L),
            ),
        )
        assertEquals("Rev 5", app.posted("ride-1")!!.extras.getCharSequence(Notification.EXTRA_TITLE))
        assertTrue(File(app.filesDir, NotificationLiveStore.FILE_NAME).isFile)

        // Stale rev 4 is ignored.
        host.scheduleOrShow(0L, NotificationRequest(id = "ride-1", title = "Stale Rev 4", body = "Old", live = LiveNotification(phase = LivePhase.Active, rev = 4L)))
        assertEquals("Rev 5", app.posted("ride-1")!!.extras.getCharSequence(Notification.EXTRA_TITLE))

        // Simulate process death by dropping in-memory cache while OS notification remains active.
        NotificationLiveStore.resetCacheForTest()

        // Stale rev 3 still rejected after restart; rev 6 accepted with FLAG_ONLY_ALERT_ONCE.
        host.scheduleOrShow(0L, NotificationRequest(id = "ride-1", title = "Stale Rev 3", body = "Old", live = LiveNotification(phase = LivePhase.Active, rev = 3L)))
        assertEquals("Rev 5", app.posted("ride-1")!!.extras.getCharSequence(Notification.EXTRA_TITLE))

        // Unsigned 64-bit rev > Long.MAX_VALUE (high bit set) is newer than 5.
        val highBitRev = Long.MIN_VALUE + 1L
        host.scheduleOrShow(0L, NotificationRequest(id = "ride-1", title = "High Rev", body = "Updated", live = LiveNotification(phase = LivePhase.Active, rev = highBitRev)))
        val highPosted = app.posted("ride-1")!!
        assertEquals("High Rev", highPosted.extras.getCharSequence(Notification.EXTRA_TITLE))
        assertTrue((highPosted.flags and Notification.FLAG_ONLY_ALERT_ONCE) != 0)

        // Cancel in OS directly (simulating user dismissal/reboot) + restart -> reconciled & pruned.
        app.notificationManager().cancel("ride-1", NativeNotificationsHost.stableNotificationId("ride-1"))
        NotificationLiveStore.resetCacheForTest()

        // Rev 1 is now accepted as a fresh notification (not stale, not alert-once).
        host.scheduleOrShow(0L, NotificationRequest(id = "ride-1", title = "Fresh Rev 1", body = "New ride", live = LiveNotification(phase = LivePhase.Active, rev = 1L)))
        val fresh = app.posted("ride-1")!!
        assertEquals("Fresh Rev 1", fresh.extras.getCharSequence(Notification.EXTRA_TITLE))
        assertFalse((fresh.flags and Notification.FLAG_ONLY_ALERT_ONCE) != 0)

        // cancelNotification clears live tracking.
        host.cancelNotification(0L, "ride-1")
        assertNull(app.posted("ride-1"))
        host.scheduleOrShow(0L, NotificationRequest(id = "ride-1", title = "After Cancel Rev 0", body = "Reborn", live = LiveNotification(phase = LivePhase.Active, rev = 0L)))
        assertEquals("After Cancel Rev 0", app.posted("ride-1")!!.extras.getCharSequence(Notification.EXTRA_TITLE))

        // cancelAll clears live tracking.
        host.cancelAll(0L)
        assertFalse(File(app.filesDir, NotificationLiveStore.FILE_NAME).exists())
        host.dispose()
    }

    @Test
    fun endedPhaseSetsTimeoutOrCancelsImmediatelyAndRespectsMonotonicRev() {
        val nowMs = 1_700_000_000_000L
        NotificationLivePlatform.setClockForTest { nowMs }
        val host = AndroidNotificationsHost(app, mainExecutor = direct)

        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "order-1",
                title = "Delivering",
                body = "ETA 5m",
                live = LiveNotification(phase = LivePhase.Active, rev = 10L),
            ),
        )

        // Stale Ended rev 9 is ignored.
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "order-1",
                title = "Stale Delivered",
                body = "Old",
                live = LiveNotification(phase = LivePhase.Ended, rev = 9L),
            ),
        )
        assertTrue((app.posted("order-1")!!.flags and Notification.FLAG_ONGOING_EVENT) != 0)

        // Ended with future dismissAfterEpochS (+120s) sets timeoutAfter and clears ongoing.
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "order-1",
                title = "Delivered!",
                body = "Left at front door",
                live = LiveNotification(
                    phase = LivePhase.Ended,
                    rev = 11L,
                    dismissAfterEpochS = (nowMs / 1000L) + 120L,
                    progress = LiveProgress(value = 1.0f),
                ),
            ),
        )
        val ended = app.posted("order-1")!!
        assertFalse((ended.flags and Notification.FLAG_ONGOING_EVENT) != 0)
        assertTrue((ended.flags and Notification.FLAG_AUTO_CANCEL) != 0)
        assertTrue((ended.flags and Notification.FLAG_ONLY_ALERT_ONCE) != 0)
        assertEquals(120_000L, ended.timeoutAfter)

        // Ended with dismissAfterEpochS <= now cancels immediately.
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "order-2",
                title = "Active",
                body = "Running",
                live = LiveNotification(phase = LivePhase.Active, rev = 1L),
            ),
        )
        assertNotNull(app.posted("order-2"))
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "order-2",
                title = "Done",
                body = "Immediate dismiss",
                live = LiveNotification(
                    phase = LivePhase.Ended,
                    rev = 2L,
                    dismissAfterEpochS = (nowMs / 1000L) - 5L,
                ),
            ),
        )
        assertNull(app.posted("order-2"))
        host.dispose()
    }

    @Test
    fun liveNotificationReusesBodyTapActionsInlineReplyAndDeepLinks() {
        app.registerLauncherActivity()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)

        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "chat-live",
                title = "Courier Chat",
                body = "At the gate",
                url = "myapp://order/42",
                actions = listOf(
                    NotificationAction(id = "call", label = "Call", foreground = false),
                    NotificationAction(
                        id = "reply",
                        label = "Reply",
                        kind = NotificationActionKind.TextInput,
                        inputPlaceholder = "Instructions...",
                    ),
                ),
                data = listOf(NotificationDataEntry(key = "order_id", value = "42")),
                live = LiveNotification(phase = LivePhase.Active, rev = 1L),
            ),
        )

        val posted = app.posted("chat-live")!!
        assertEquals(2, posted.actions.size)

        // Body tap through launch intent.
        val bodyIntent = Shadows.shadowOf(posted.contentIntent).savedIntent
        assertTrue(host.handleLaunchIntent(bodyIntent))

        // Background button tap.
        val callIntent = Shadows.shadowOf(posted.actions[0].actionIntent).savedIntent
        NotificationActionReceiver().onReceive(app, callIntent)

        // Inline reply action.
        val replyIntent = Intent(Shadows.shadowOf(posted.actions[1].actionIntent).savedIntent)
        val remoteInput = posted.actions[1].remoteInputs.single()
        RemoteInput.addResultsToIntent(
            arrayOf(remoteInput),
            replyIntent,
            Bundle().apply { putCharSequence(NotificationIntents.REPLY_KEY, "Leave by porch") },
        )
        NotificationActionReceiver().onReceive(app, replyIntent)

        val events = host.pollEvents(0L)
        assertEquals(3, events.size)
        assertEquals(NotificationEventKind.Clicked, events[0].kind)
        assertEquals("myapp://order/42", events[0].url)
        assertTrue(events[0].foreground)
        assertEquals(NotificationEventKind.Clicked, events[1].kind)
        assertEquals("call", events[1].actionId)
        assertFalse(events[1].foreground)
        assertEquals(NotificationEventKind.Replied, events[2].kind)
        assertEquals("reply", events[2].actionId)
        assertEquals("Leave by porch", events[2].replyText)
        host.dispose()
    }

    @Test
    fun liveValidationRejectsOutOfBoundsFields() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val invalid = listOf(
            LiveNotification(compactLabel = "x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES + 1)),
            LiveNotification(stateBytes = ByteArray(NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_STATE_BYTES + 1)),
            LiveNotification(progress = LiveProgress(value = 1.5f)),
            LiveNotification(progress = LiveProgress(value = Float.NaN)),
            LiveNotification(
                progress = LiveProgress(
                    segments = List(NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_SEGMENTS + 1) {
                        LiveProgressSegment(10, 0xFFFFFFFF.toInt())
                    },
                ),
            ),
            LiveNotification(
                progress = LiveProgress(
                    milestones = List(NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_MILESTONES + 1) {
                        LiveProgressMilestone(0.5f, null)
                    },
                ),
            ),
            LiveNotification(progress = LiveProgress(milestones = listOf(LiveProgressMilestone(-0.1f, null)))),
        )
        for (bad in invalid) {
            assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
                host.scheduleOrShow(0L, NotificationRequest(id = "bad-live", title = "Title", live = bad))
            }
        }
        host.dispose()
    }

    @Test
    fun fcmPushToUpdateHandlesStartUpdateEndAndSanitizesIconsAndRev() {
        val adapter = RecordingApi36Adapter(canPromote = true)
        NotificationLivePlatform.setApi36AdapterForTest(adapter, 36)
        val nowMs = 1_700_000_000_000L
        NotificationLivePlatform.setClockForTest { nowMs }
        val host = AndroidNotificationsHost(app, mainExecutor = direct)

        // Start via FCM data push with segments, milestones, timer, and untrusted file:// icon (rejected).
        val startResult = NativeNotificationsHost.onRemotePushReceived(
            app,
            "fcm-msg-1",
            null,
            null,
            null,
            true,
            mapOf(
                NotificationLivePush.KEY_OP to "start",
                NotificationLivePush.KEY_ID to "pkg-9",
                NotificationLivePush.KEY_REV to "1",
                NotificationLivePush.KEY_TITLE to "Out for delivery",
                NotificationLivePush.KEY_BODY to "2 stops away",
                NotificationLivePush.KEY_COMPACT_LABEL to "2 stops",
                NotificationLivePush.KEY_PROGRESS to "0.75",
                NotificationLivePush.KEY_ACCENT_RGBA to "#2563EBFF",
                NotificationLivePush.KEY_SEGMENTS to "50:#2563EBFF,50:#CBD5E1FF",
                NotificationLivePush.KEY_MILESTONES to "0.5:#10B981FF",
                NotificationLivePush.KEY_FILL_BY_PROGRESS to "true",
                NotificationLivePush.KEY_TRACKER_ICON to "file:///etc/passwd",
                NotificationLivePush.KEY_START_ICON to "android.resource://${app.packageName}/drawable/ic_x",
                NotificationLivePush.KEY_TIMER_MS to "${nowMs + 300_000L}",
                NotificationLivePush.KEY_TIMER_COUNTDOWN to "true",
                NotificationLivePush.KEY_URL to "myapp://track/9",
            ),
            nowMs,
        )
        assertNull("live push is consumed directly and not queued as generic push", startResult)
        assertTrue(host.pollPushMessages(0L).isEmpty())

        val started = app.posted("pkg-9")!!
        assertEquals("Out for delivery", started.extras.getCharSequence(Notification.EXTRA_TITLE))
        assertEquals(75, adapter.lastProgressValue)
        assertEquals(2, adapter.lastSegments.size)
        assertEquals(1, adapter.lastPoints.size)
        assertEquals(true, adapter.lastStyledByProgress)
        assertEquals("2 stops", adapter.lastShortCriticalText)
        assertNull("file:// icon rejected on remote push", adapter.lastTrackerIcon)
        assertNull("android.resource:// icon rejected on remote push", adapter.lastStartIcon)
        assertTrue(started.extras.getBoolean(Notification.EXTRA_CHRONOMETER_COUNT_DOWN))

        // Negative rev is rejected safely without altering notification.
        NativeNotificationsHost.onRemotePushReceived(
            app,
            "fcm-msg-bad",
            null,
            null,
            null,
            true,
            mapOf(
                NotificationLivePush.KEY_OP to "update",
                NotificationLivePush.KEY_ID to "pkg-9",
                NotificationLivePush.KEY_REV to "-5",
                NotificationLivePush.KEY_TITLE to "Tampered",
            ),
            nowMs,
        )
        assertEquals("Out for delivery", app.posted("pkg-9")!!.extras.getCharSequence(Notification.EXTRA_TITLE))

        // Update with rev = 2 succeeds with FLAG_ONLY_ALERT_ONCE.
        NativeNotificationsHost.onRemotePushReceived(
            app,
            "fcm-msg-2",
            null,
            null,
            null,
            true,
            mapOf(
                NotificationLivePush.KEY_OP to "update",
                NotificationLivePush.KEY_ID to "pkg-9",
                NotificationLivePush.KEY_REV to "2",
                NotificationLivePush.KEY_TITLE to "Arriving now",
                NotificationLivePush.KEY_PROGRESS to "0.95",
            ),
            nowMs,
        )
        val updated = app.posted("pkg-9")!!
        assertEquals("Arriving now", updated.extras.getCharSequence(Notification.EXTRA_TITLE))
        assertTrue((updated.flags and Notification.FLAG_ONLY_ALERT_ONCE) != 0)

        // Drawable-only sanitization helper check.
        assertEquals("res://drawable/ic_truck_24", NotificationLivePush.sanitizePushIconUri("res://drawable/ic_truck_24"))
        assertNull(NotificationLivePush.sanitizePushIconUri("res://drawable/../evil"))
        assertNull(NotificationLivePush.sanitizePushIconUri("file:///data/data/app/x.png"))

        // End with immediate dismiss (dismiss_after_s = 0) cancels notification.
        NativeNotificationsHost.onRemotePushReceived(
            app,
            "fcm-msg-3",
            null,
            null,
            null,
            true,
            mapOf(
                NotificationLivePush.KEY_OP to "end",
                NotificationLivePush.KEY_ID to "pkg-9",
                NotificationLivePush.KEY_REV to "3",
                NotificationLivePush.KEY_DISMISS_AFTER_S to "0",
            ),
            nowMs,
        )
        assertNull(app.posted("pkg-9"))
        host.dispose()
    }
}
