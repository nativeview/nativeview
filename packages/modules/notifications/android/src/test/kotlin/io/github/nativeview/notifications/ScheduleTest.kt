package io.github.nativeview.notifications

import android.app.AlarmManager
import android.app.Application
import android.app.Notification
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationActionKind
import io.github.nativeview.hybrid.NotificationAttachment
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationTrigger
import io.github.nativeview.hybrid.NotificationTriggerKind
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import org.junit.After
import org.junit.Assert.assertArrayEquals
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
import org.robolectric.shadows.ShadowAlarmManager
import java.io.File
import java.util.Calendar
import java.util.TimeZone
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class ScheduleTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }
    private val berlin: TimeZone = TimeZone.getTimeZone("Europe/Berlin")

    private fun alarms(): List<ShadowAlarmManager.ScheduledAlarm> =
        Shadows.shadowOf(app.getSystemService(Context.ALARM_SERVICE) as AlarmManager).scheduledAlarms

    private fun alarmFor(id: String) = alarms().single {
        Shadows.shadowOf(it.operation).savedIntent.getStringExtra(NotificationActionReceiver.EXTRA_ID) == id
    }

    private fun delay(seconds: Long, repeats: Boolean = false, exact: Boolean = false) =
        NotificationTrigger(kind = NotificationTriggerKind.DelaySeconds, valueI64 = seconds, repeats = repeats, exact = exact)

    private fun request(id: String, trigger: NotificationTrigger?, title: String = "Title $id") =
        NotificationRequest(id = id, title = title, body = "Body", trigger = trigger)

    private fun berlinMs(y: Int, mo: Int, d: Int, h: Int, mi: Int): Long = Calendar.getInstance(berlin).run {
        clear()
        set(y, mo - 1, d, h, mi, 0)
        timeInMillis
    }

    @Before
    fun setUp() {
        resetNotificationState(app)
        app.grantPostNotifications()
        ShadowAlarmManager.setCanScheduleExactAlarms(false)
    }

    @After
    fun tearDown() = resetNotificationState(app)

    @Test
    fun calendarAndRepeatMathFollowsLocalTimeWeekdaysAndDst() {
        fun daily(h: Int, m: Int) = NotificationContent.Trigger(NotificationContent.TRIGGER_CALENDAR_DAILY, 0, h, m, 0, true, false)
        fun weekly(wd: Int, h: Int, m: Int) =
            NotificationContent.Trigger(NotificationContent.TRIGGER_CALENDAR_WEEKLY, 0, h, m, wd, true, false)
        // Wednesday 2026-12-09 10:00 Berlin.
        val now = berlinMs(2026, 12, 9, 10, 0)
        assertEquals(berlinMs(2026, 12, 9, 18, 30), NotificationScheduler.nextCalendar(daily(18, 30), now, berlin))
        assertEquals(berlinMs(2026, 12, 10, 9, 0), NotificationScheduler.nextCalendar(daily(9, 0), now, berlin))
        assertEquals("exactly now is not 'after now'", berlinMs(2026, 12, 10, 10, 0),
            NotificationScheduler.nextCalendar(daily(10, 0), now, berlin))
        assertEquals(berlinMs(2026, 12, 14, 8, 0), NotificationScheduler.nextCalendar(weekly(1, 8, 0), now, berlin))
        assertEquals(berlinMs(2026, 12, 13, 8, 0), NotificationScheduler.nextCalendar(weekly(7, 8, 0), now, berlin))
        assertEquals(berlinMs(2026, 12, 9, 11, 0), NotificationScheduler.nextCalendar(weekly(3, 11, 0), now, berlin))
        assertEquals(berlinMs(2026, 12, 16, 9, 0), NotificationScheduler.nextCalendar(weekly(3, 9, 0), now, berlin))
        // Across the 2026-03-29 DST switch a daily 09:00 stays 09:00 local (23h gap, not 24h).
        val beforeDst = berlinMs(2026, 3, 28, 9, 0)
        val afterDst = NotificationScheduler.nextCalendar(daily(9, 0), beforeDst, berlin)
        assertEquals(berlinMs(2026, 3, 29, 9, 0), afterDst)
        assertEquals(23L * 3600_000, afterDst - beforeDst)

        // Interval repeats catch up past missed periods instead of firing a burst.
        val every90 = NotificationContent.Trigger(NotificationContent.TRIGGER_DELAY_SECONDS, 90, 0, 0, 0, true, false)
        assertEquals(1_090_000L, NotificationScheduler.nextRepeat(every90, 1_000_000L, 1_000_000L, berlin))
        assertEquals(1_000_000L + 4 * 90_000L, NotificationScheduler.nextRepeat(every90, 1_000_000L, 1_300_000L, berlin))
        assertEquals(5_000_000L, NotificationScheduler.nextRepeat(every90, 5_000_000L, 1_000_000L, berlin))
        val ts = NotificationContent.Trigger(NotificationContent.TRIGGER_UNIX_TIMESTAMP_MS, 42, 0, 0, 0, false, false)
        assertEquals(42L, NotificationScheduler.firstFire(ts, 1_000L, berlin))
    }

    @Test
    fun exactAlarmsOnlyWithPermissionOtherwiseCleanInexactFallback() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val before = System.currentTimeMillis()

        // Android 14 default: exact alarm access denied -> inexact, never SecurityException.
        host.scheduleOrShow(0L, request("exact-denied", delay(120, exact = true)))
        val denied = alarmFor("exact-denied")
        assertTrue(denied.isAllowWhileIdle)
        assertTrue(denied.windowLengthMs != ShadowAlarmManager.WINDOW_EXACT)
        assertEquals(AlarmManager.RTC_WAKEUP, denied.getType())
        assertTrue(denied.triggerAtMs >= before + 120_000 && denied.triggerAtMs <= System.currentTimeMillis() + 120_000)

        ShadowAlarmManager.setCanScheduleExactAlarms(true)
        host.scheduleOrShow(0L, request("exact-ok", delay(120, exact = true)))
        assertEquals(ShadowAlarmManager.WINDOW_EXACT, alarmFor("exact-ok").windowLengthMs)
        host.scheduleOrShow(0L, request("inexact", delay(120, exact = false)))
        assertTrue(alarmFor("inexact").windowLengthMs != ShadowAlarmManager.WINDOW_EXACT)

        // Re-scheduling the same id replaces its alarm and pending entry.
        host.scheduleOrShow(0L, request("inexact", delay(300), title = "Renamed"))
        assertEquals(3, alarms().size)
        val pending = host.listPending(0L).associateBy { it.id }
        assertEquals(setOf("exact-denied", "exact-ok", "inexact"), pending.keys)
        assertEquals("Renamed", pending.getValue("inexact").title)
        assertEquals(alarmFor("inexact").triggerAtMs, pending.getValue("inexact").nextFireUnixMs)
        assertFalse(pending.getValue("inexact").repeats)
        assertNull("scheduling posts nothing yet", app.posted("inexact"))
        host.dispose()
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.R])
    fun preApi31ExactNeedsNoPermission() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, request("r-exact", delay(60, exact = true)))
        assertEquals(ShadowAlarmManager.WINDOW_EXACT, alarmFor("r-exact").windowLengthMs)
        host.dispose()
    }

    @Test
    fun alarmReceiverPostsDueNotificationAndReschedulesOnlyRepeatingOnes() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, request("once", delay(60)))
        host.scheduleOrShow(0L, request("every-2m", delay(120, repeats = true)))
        val onceAt = alarmFor("once").triggerAtMs
        val repeatAt = alarmFor("every-2m").triggerAtMs

        // An alarm arriving well before its due time (clock moved back) re-arms without posting.
        NotificationScheduler.fire(app, "once", onceAt - 10 * 60_000)
        assertNull(app.posted("once"))
        assertEquals(onceAt, alarmFor("once").triggerAtMs)

        NotificationScheduler.fire(app, "once", onceAt)
        assertEquals("Title once", app.posted("once")!!.extras.getCharSequence(Notification.EXTRA_TITLE))
        assertTrue("a delivered one-shot releases its alarm", alarms().none {
            Shadows.shadowOf(it.operation).savedIntent.getStringExtra(NotificationActionReceiver.EXTRA_ID) == "once"
        })
        assertEquals(listOf("every-2m"), host.listPending(0L).map { it.id })

        NotificationScheduler.fire(app, "every-2m", repeatAt + 5_000)
        assertNotNull(app.posted("every-2m"))
        val next = host.listPending(0L).single()
        assertEquals(repeatAt + 120_000, next.nextFireUnixMs)
        assertTrue(next.repeats)
        assertEquals(repeatAt + 120_000, alarmFor("every-2m").triggerAtMs)

        // Real receiver path: a past timestamp is due immediately; unknown ids are ignored.
        host.scheduleOrShow(
            0L,
            request("past", NotificationTrigger(kind = NotificationTriggerKind.UnixTimestampMs, valueI64 = 1_000L)),
        )
        val receiver = NotificationAlarmReceiver()
        receiver.onReceive(app, Shadows.shadowOf(alarmFor("past").operation).savedIntent)
        receiver.onReceive(app, Intent(NotificationScheduler.ACTION_FIRE).putExtra(NotificationActionReceiver.EXTRA_ID, "nope"))
        receiver.onReceive(app, Intent("other").putExtra(NotificationActionReceiver.EXTRA_ID, "every-2m"))
        assertNotNull(app.posted("past"))
        assertEquals(listOf("every-2m"), host.listPending(0L).map { it.id })
        host.dispose()
    }

    @Test
    fun binaryStoreRoundTripsEveryFieldAndReadsCorruptFilesAsEmpty() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val full = NotificationRequest(
            id = "full-1",
            title = "Standup 🚀",
            body = "Line 1\n\tLine 2",
            subtitle = "Team",
            tag = "daily",
            urgency = NotificationUrgency.Critical,
            silent = true,
            badge = 4,
            url = "myapp://standup",
            trigger = NotificationTrigger(
                kind = NotificationTriggerKind.CalendarWeekly,
                hour = 9,
                minute = 15,
                weekday = 2,
                repeats = true,
                exact = true,
            ),
            actions = listOf(
                NotificationAction(id = "join", label = "Join", foreground = true, destructive = true),
                NotificationAction(
                    id = "reply",
                    label = "Reply",
                    kind = NotificationActionKind.TextInput,
                    inputPlaceholder = "Note",
                    submitLabel = "Send",
                ),
            ),
            attachments = listOf(NotificationAttachment(uri = "asset://img/logo.png", mimeType = "image/png")),
            data = listOf(NotificationDataEntry(key = "room", value = "42"), NotificationDataEntry(key = "e", value = "")),
        )
        host.scheduleOrShow(0L, full)
        val file = File(app.filesDir, NotificationScheduleStore.FILE_NAME)
        assertArrayEquals(byteArrayOf(0x4E, 0x56, 0x53, 0x4E), file.readBytes().copyOf(4))

        val stored = NotificationScheduleStore.load(app).single()
        val expected = full.toContent()
        val c = stored.content
        assertEquals(expected.id, c.id)
        assertEquals(expected.title, c.title)
        assertEquals(expected.body, c.body)
        assertEquals(expected.subtitle, c.subtitle)
        assertEquals(expected.tag, c.tag)
        assertEquals(expected.urgency, c.urgency)
        assertEquals(expected.silent, c.silent)
        assertEquals(4, c.badge)
        assertEquals(expected.url, c.url)
        assertEquals(listOf(9, 15, 2, 1), listOf(c.trigger.hour, c.trigger.minute, c.trigger.weekday, if (c.trigger.exact) 1 else 0))
        assertEquals(NotificationContent.TRIGGER_CALENDAR_WEEKLY, c.trigger.kind)
        assertTrue(c.trigger.repeats)
        assertEquals(listOf("join", "reply"), c.actions.map { it.id })
        assertTrue(c.actions[0].foreground && c.actions[0].destructive)
        assertEquals("Note", c.actions[1].inputPlaceholder)
        assertEquals("Send", c.actions[1].submitLabel)
        assertEquals("asset://img/logo.png", c.attachments.single().uri)
        assertEquals("image/png", c.attachments.single().mimeType)
        assertEquals(expected.data, c.data)

        val good = file.readBytes()
        file.writeBytes(good.copyOf(good.size - 3))
        assertTrue("truncated file reads as empty", NotificationScheduleStore.load(app).isEmpty())
        file.writeBytes(byteArrayOf(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12))
        assertTrue("foreign file reads as empty", NotificationScheduleStore.load(app).isEmpty())
        file.writeBytes(good.copyOf().also { it[11] = 0x7F })
        assertTrue("count beyond the cap reads as empty", NotificationScheduleStore.load(app).isEmpty())
        file.writeBytes(good)
        assertEquals(1, host.listPending(0L).size)
        host.dispose()
    }

    @Test
    fun pendingListIsCappedByEvictingTheOldestAndItsAlarm() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val cap = NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_LIST
        for (i in 0..cap) host.scheduleOrShow(0L, request("p-$i", delay(600L + i)))
        val ids = host.listPending(0L).map { it.id }
        assertEquals(cap, ids.size)
        assertEquals("p-1", ids.first())
        assertEquals("p-$cap", ids.last())
        assertTrue(alarms().none { Shadows.shadowOf(it.operation).savedIntent.getStringExtra(NotificationActionReceiver.EXTRA_ID) == "p-0" })
        assertEquals(cap, alarms().size)
        host.dispose()
    }

    @Test
    fun bootReceiverRestoresAlarmsRecomputesCalendarAndDeliversOverdue() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, request("later", delay(3600)))
        host.scheduleOrShow(
            0L,
            request("daily", NotificationTrigger(kind = NotificationTriggerKind.CalendarDaily, hour = 7, minute = 30, repeats = true)),
        )
        val laterAt = alarmFor("later").triggerAtMs
        // Reboot: the OS drops every alarm; a one-shot came due while the device was off.
        for (id in listOf("later", "daily")) NotificationScheduler.disarm(app, id)
        assertTrue(alarms().isEmpty())
        val missed = request("missed", delay(60)).toContent()
        NotificationScheduleStore.save(
            app,
            NotificationScheduleStore.load(app) +
                NotificationScheduleStore.Entry(NotificationValidator.sanitize(missed), System.currentTimeMillis() - 1_000),
        )

        val receiver = NotificationBootReceiver()
        receiver.onReceive(app, Intent("android.intent.action.SOMETHING_ELSE"))
        assertTrue(alarms().isEmpty())
        receiver.onReceive(app, Intent(Intent.ACTION_BOOT_COMPLETED))

        assertEquals(laterAt, alarmFor("later").triggerAtMs)
        val daily = Calendar.getInstance().apply { timeInMillis = alarmFor("daily").triggerAtMs }
        assertEquals(7, daily.get(Calendar.HOUR_OF_DAY))
        assertEquals(30, daily.get(Calendar.MINUTE))
        assertNotNull("overdue one-shot delivered once on boot", app.posted("missed"))
        assertEquals(setOf("later", "daily"), host.listPending(0L).map { it.id }.toSet())

        for (action in listOf(
            Intent.ACTION_MY_PACKAGE_REPLACED,
            Intent.ACTION_TIME_CHANGED,
            Intent.ACTION_TIMEZONE_CHANGED,
            AlarmManager.ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED,
        )) {
            assertTrue(action, NotificationBootReceiver.handles(action))
        }
        host.dispose()
    }

    @Test
    fun cancelRemovesDeliveredPendingAndAlarmsAndListDeliveredFiltersForeignNotifications() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, request("shown-1", null))
        host.scheduleOrShow(0L, request("shown-2", null))
        host.scheduleOrShow(0L, request("queued-1", delay(600)))
        host.scheduleOrShow(0L, request("queued-2", delay(900)))
        @Suppress("DEPRECATION")
        app.notificationManager().notify(7, Notification.Builder(app).setSmallIcon(android.R.drawable.ic_dialog_info).build())
        assertEquals(setOf("shown-1", "shown-2"), host.listDelivered(0L).toSet())

        // Showing an id immediately drops its pending schedule; scheduling an id removes it from the shade.
        host.scheduleOrShow(0L, request("queued-2", null))
        assertNotNull(app.posted("queued-2"))
        assertEquals(listOf("queued-1"), host.listPending(0L).map { it.id })
        host.scheduleOrShow(0L, request("shown-2", delay(60)))
        assertNull(app.posted("shown-2"))

        host.cancelNotification(0L, "queued-1")
        host.cancelNotification(0L, "shown-1")
        assertEquals(listOf("shown-2"), host.listPending(0L).map { it.id })
        assertEquals(listOf("queued-2"), host.listDelivered(0L))
        assertEquals(1, alarms().size)

        host.cancelAll(0L)
        assertTrue(host.listPending(0L).isEmpty())
        assertTrue(host.listDelivered(0L).isEmpty())
        assertTrue(alarms().isEmpty())
        assertFalse(File(app.filesDir, NotificationScheduleStore.FILE_NAME).exists())
        host.dispose()
    }

    @Test
    fun invalidTriggersDeniedPermissionAndUnknownChannelsAreRejected() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val bad = listOf(
            delay(0),
            delay(59, repeats = true),
            NotificationTrigger(kind = NotificationTriggerKind.UnixTimestampMs, valueI64 = 0),
            NotificationTrigger(kind = NotificationTriggerKind.UnixTimestampMs, valueI64 = 5, repeats = true),
            NotificationTrigger(kind = NotificationTriggerKind.CalendarDaily, hour = 24),
            NotificationTrigger(kind = NotificationTriggerKind.CalendarDaily, minute = 60),
            NotificationTrigger(kind = NotificationTriggerKind.CalendarWeekly, weekday = 0),
            NotificationTrigger(kind = NotificationTriggerKind.CalendarWeekly, weekday = 8),
        )
        for (t in bad) assertDirectError(WireCodec.ModStatus.INVALID_ARG) { host.scheduleOrShow(0L, request("bad", t)) }
        assertDirectError(WireCodec.ModStatus.NOT_FOUND) {
            host.scheduleOrShow(0L, request("ch", delay(60)).copy(channelId = "missing"))
        }
        // Immediate trigger is an ordinary post.
        host.scheduleOrShow(0L, request("now", NotificationTrigger(kind = NotificationTriggerKind.Immediate)))
        assertNotNull(app.posted("now"))
        Shadows.shadowOf(app).denyPermissions(android.Manifest.permission.POST_NOTIFICATIONS)
        assertDirectError(WireCodec.ModStatus.PERMISSION_DENIED) { host.scheduleOrShow(0L, request("denied", delay(60))) }
        assertTrue(host.listPending(0L).isEmpty())
        assertTrue(alarms().isEmpty())
        host.dispose()
    }

    private fun cal(kind: Int, h: Int, m: Int, wd: Int = 0, repeats: Boolean = true) =
        NotificationContent.Trigger(kind, 0, h, m, wd, repeats, false)

    @Test
    fun dstGapsAndFallBackNeverDriftOrDoubleFire() {
        val daily0230 = cal(NotificationContent.TRIGGER_CALENDAR_DAILY, 2, 30)
        // Spring forward 2026-03-29 02:00 -> 03:00: the nonexistent 02:30 resolves after the gap...
        val gapDay = NotificationScheduler.nextCalendar(daily0230, berlinMs(2026, 3, 28, 12, 0), berlin)
        assertEquals(berlinMs(2026, 3, 29, 3, 30), gapDay)
        // ...and the following days are back at 02:30, not drifted to 03:30.
        val nextDay = NotificationScheduler.nextRepeat(daily0230, gapDay, gapDay + 1, berlin)
        assertEquals(berlinMs(2026, 3, 30, 2, 30), nextDay)
        val weekly = cal(NotificationContent.TRIGGER_CALENDAR_WEEKLY, 2, 30, wd = 1)
        assertEquals(berlinMs(2026, 3, 30, 2, 30), NotificationScheduler.nextCalendar(weekly, berlinMs(2026, 3, 27, 12, 0), berlin))

        // Fall back 2026-10-25 03:00 -> 02:00: 02:30 happens twice; deliver once that day.
        val first = NotificationScheduler.nextCalendar(daily0230, berlinMs(2026, 10, 24, 12, 0), berlin)
        val next = NotificationScheduler.nextRepeat(daily0230, first, first + 60_000, berlin)
        assertEquals(berlinMs(2026, 10, 26, 2, 30), next)
        val weeklySun = cal(NotificationContent.TRIGGER_CALENDAR_WEEKLY, 2, 30, wd = 7)
        val sun = NotificationScheduler.nextCalendar(weeklySun, berlinMs(2026, 10, 24, 12, 0), berlin)
        assertEquals(berlinMs(2026, 11, 1, 2, 30), NotificationScheduler.nextRepeat(weeklySun, sun, sun + 60_000, berlin))
    }

    @Test
    fun hugeDelaysAndTimestampsAreCappedWithoutOverflow() {
        val now = 1_800_000_000_000L
        val maxDelay = NotificationContent.Trigger(NotificationContent.TRIGGER_DELAY_SECONDS, Long.MAX_VALUE, 0, 0, 0, true, false)
        val first = NotificationScheduler.firstFire(maxDelay, now, berlin)
        assertTrue(first > now)
        assertTrue(first <= now + NotificationScheduler.MAX_HORIZON_MS)
        val repeat = NotificationScheduler.nextRepeat(maxDelay, now, now + 5, berlin)
        assertTrue(repeat > now && repeat <= now + 5 + NotificationScheduler.MAX_HORIZON_MS)
        val farTs = NotificationContent.Trigger(NotificationContent.TRIGGER_UNIX_TIMESTAMP_MS, Long.MAX_VALUE, 0, 0, 0, false, false)
        assertEquals(now + NotificationScheduler.MAX_HORIZON_MS, NotificationScheduler.firstFire(farTs, now, berlin))

        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, request("forever", delay(Long.MAX_VALUE, repeats = true)))
        val at = alarmFor("forever").triggerAtMs
        assertTrue(at > System.currentTimeMillis())
        host.dispose()
    }

    @Test
    fun timeZoneChangeRecomputesCalendarTriggersBeforeOverdueCheck() {
        val saved = TimeZone.getDefault()
        try {
            TimeZone.setDefault(TimeZone.getTimeZone("America/New_York"))
            val host = AndroidNotificationsHost(app, mainExecutor = direct)
            host.scheduleOrShow(
                0L,
                request("daily", NotificationTrigger(kind = NotificationTriggerKind.CalendarDaily, hour = 9, repeats = true)),
            )
            // The device moves to Tokyo: the stored instant (09:00 New York) is now some other local time.
            TimeZone.setDefault(TimeZone.getTimeZone("Asia/Tokyo"))
            NotificationBootReceiver().onReceive(app, Intent(Intent.ACTION_TIMEZONE_CHANGED))
            val local = Calendar.getInstance().apply { timeInMillis = alarmFor("daily").triggerAtMs }
            assertEquals(9, local.get(Calendar.HOUR_OF_DAY))
            assertEquals(0, local.get(Calendar.MINUTE))
            assertTrue(local.timeInMillis > System.currentTimeMillis())
            assertNull("recomputed, not treated as overdue", app.posted("daily"))
            host.dispose()
        } finally {
            TimeZone.setDefault(saved)
        }
    }

    @Test
    fun concurrentDuplicateAlarmsDeliverARepeatOnceAndAdvanceOnePeriod() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, request("tick", delay(120, repeats = true)))
        val due = alarmFor("tick").triggerAtMs
        val barrier = java.util.concurrent.CyclicBarrier(4)
        val threads = List(4) { Thread { barrier.await(); NotificationScheduler.fire(app, "tick", due + 1_000) } }
        threads.forEach(Thread::start)
        threads.forEach { it.join(5_000) }
        assertEquals(due + 120_000, host.listPending(0L).single().nextFireUnixMs)
        assertEquals(due + 120_000, alarmFor("tick").triggerAtMs)
        assertNotNull(app.posted("tick"))
        host.dispose()
    }

    @Test
    fun storeWriteFailuresSurfaceAsIoError() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val dir = app.filesDir
        assertTrue(dir.setWritable(false))
        try {
            assertDirectError(WireCodec.ModStatus.IO_ERROR) { host.scheduleOrShow(0L, request("ro", delay(60))) }
            assertTrue("no alarm armed for an unsaved schedule", alarms().isEmpty())
        } finally {
            dir.setWritable(true)
        }
        host.scheduleOrShow(0L, request("rw", delay(60)))
        assertEquals(listOf("rw"), host.listPending(0L).map { it.id })
        host.dispose()
    }

    @Test
    fun storeRejectsOversizedFieldsTrailingBytesAndDuplicateIds() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, request("a", delay(60)))
        val file = File(app.filesDir, NotificationScheduleStore.FILE_NAME)
        val good = file.readBytes()
        file.writeBytes(good + byteArrayOf(0))
        assertTrue("trailing bytes", NotificationScheduleStore.load(app).isEmpty())

        val oversized = java.io.ByteArrayOutputStream().also { bos ->
            java.io.DataOutputStream(bos).apply {
                writeInt(0x4E56534E); writeInt(2); writeInt(1); writeLong(1L); writeShort(0xFFFF)
            }
        }.toByteArray()
        file.writeBytes(oversized + ByteArray(16))
        assertTrue("id length over its cap is rejected before allocation", NotificationScheduleStore.load(app).isEmpty())

        val entry = NotificationScheduleStore.Entry(NotificationValidator.sanitize(request("dup", delay(60)).toContent()), 5L)
        val other = NotificationScheduleStore.Entry(
            NotificationValidator.sanitize(request("dup", delay(90), title = "Second").toContent()), 6L,
        )
        NotificationScheduleStore.save(app, listOf(entry, other))
        val loaded = NotificationScheduleStore.load(app).single()
        assertEquals("Title dup", loaded.content.title)
        assertEquals(5L, loaded.nextFireMs)
        host.dispose()
    }
}
