package io.github.nativeview.notifications

import android.Manifest
import android.app.Activity
import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Looper
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.BinReader
import io.github.nativeview.host.BinWriter
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationActionKind
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.hybrid.NotificationsHostRegistration
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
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
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.TIRAMISU])
class AndroidNotificationsHostTest {
    private val directExecutor = Executor { it.run() }

    private fun appContext(): Application = ApplicationProvider.getApplicationContext()

    private fun notificationManager(): NotificationManager =
        appContext().getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    private fun grantPostNotifications() {
        Shadows.shadowOf(appContext()).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
    }

    private fun denyPostNotifications() {
        Shadows.shadowOf(appContext()).denyPermissions(Manifest.permission.POST_NOTIFICATIONS)
    }

    private fun button(id: String, label: String = id) = NotificationAction(id = id, label = label)

    @Before
    fun setUp() = resetNotificationState(appContext())

    @After
    fun tearDown() = resetNotificationState(appContext())

    @Test
    @Config(sdk = [Build.VERSION_CODES.S_V2])
    fun checkAndRequestPermissionOnApi32PreTiramisu() {
        val ctx = appContext()
        val nmShadow = Shadows.shadowOf(notificationManager())
        nmShadow.setNotificationsEnabled(true)

        val host = AndroidNotificationsHost(ctx, mainExecutor = directExecutor)
        assertEquals(NotificationPermission.Granted, host.checkPermission(0L))

        var status = -999
        var perm: NotificationPermission? = null
        host.requestPermission(0L, 1L) { st, p ->
            status = st
            perm = p
        }
        assertEquals(WireCodec.ModStatus.OK.code, status)
        assertEquals(NotificationPermission.Granted, perm)

        nmShadow.setNotificationsEnabled(false)
        assertEquals(NotificationPermission.Denied, host.checkPermission(0L))
        host.dispose()
    }

    @Test
    fun checkPermissionOnApi33DistinguishesNotDeterminedGrantedAndDenied() {
        val ctx = appContext()
        val nmShadow = Shadows.shadowOf(notificationManager())
        nmShadow.setNotificationsEnabled(true)
        denyPostNotifications()

        val host = AndroidNotificationsHost(ctx, mainExecutor = directExecutor)
        assertEquals(NotificationPermission.NotDetermined, host.checkPermission(0L))

        // Without an attached Activity, requestPermission on API 33+ fails with UNSUPPORTED once.
        var callCount = 0
        var lastStatus = 0
        var lastPerm: NotificationPermission? = NotificationPermission.Granted
        host.requestPermission(0L, 10L) { st, p ->
            callCount++
            lastStatus = st
            lastPerm = p
        }
        assertEquals(1, callCount)
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, lastStatus)
        assertNull(lastPerm)

        // Granting POST_NOTIFICATIONS transitions checkPermission -> Granted (unless disabled in OS).
        grantPostNotifications()
        assertEquals(NotificationPermission.Granted, host.checkPermission(0L))

        nmShadow.setNotificationsEnabled(false)
        assertEquals(NotificationPermission.Denied, host.checkPermission(0L))

        nmShadow.setNotificationsEnabled(true)
        var grantedCount = 0
        var grantedStatus = -999
        var grantedPerm: NotificationPermission? = null
        host.requestPermission(0L, 11L) { st, p ->
            grantedCount++
            grantedStatus = st
            grantedPerm = p
        }
        assertEquals(1, grantedCount)
        assertEquals(WireCodec.ModStatus.OK.code, grantedStatus)
        assertEquals(NotificationPermission.Granted, grantedPerm)
        host.dispose()
    }

    @Test
    fun requestPermissionWithActivityAndCancelTombstoneSuppression() {
        val ctx = appContext()
        Shadows.shadowOf(notificationManager()).setNotificationsEnabled(true)
        denyPostNotifications()

        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val host = AndroidNotificationsHost(ctx, activity = activity, mainExecutor = directExecutor)

        // 1. Pre-arrival cancel tombstone suppresses both Activity prompt and callback.
        var preCancelFired = false
        host.cancel(0L, 100L)
        host.requestPermission(0L, 100L) { _, _ -> preCancelFired = true }
        assertFalse(preCancelFired)
        assertNull(Shadows.shadowOf(activity).lastRequestedPermission)

        // 2. Active request completes via onRequestPermissionsResult (denied path).
        var deniedStatus = -999
        var deniedPerm: NotificationPermission? = null
        host.requestPermission(0L, 101L) { st, p ->
            deniedStatus = st
            deniedPerm = p
        }
        val firstPrompt = Shadows.shadowOf(activity).lastRequestedPermission
        assertNotNull(firstPrompt)
        assertEquals(
            listOf(Manifest.permission.POST_NOTIFICATIONS),
            firstPrompt.requestedPermissions.toList(),
        )
        host.onRequestPermissionsResult(
            firstPrompt.requestCode,
            arrayOf(Manifest.permission.POST_NOTIFICATIONS),
            intArrayOf(PackageManager.PERMISSION_DENIED),
        )
        assertEquals(WireCodec.ModStatus.OK.code, deniedStatus)
        assertEquals(NotificationPermission.Denied, deniedPerm)
        assertEquals(NotificationPermission.Denied, host.checkPermission(0L))

        // 3. In-flight cancel suppresses late onRequestPermissionsResult delivery.
        var inFlightCancelledFired = false
        host.requestPermission(0L, 102L) { _, _ -> inFlightCancelledFired = true }
        val secondPrompt = Shadows.shadowOf(activity).lastRequestedPermission
        assertNotNull(secondPrompt)
        host.cancel(0L, 102L)
        grantPostNotifications()
        host.onRequestPermissionsResult(
            secondPrompt.requestCode,
            arrayOf(Manifest.permission.POST_NOTIFICATIONS),
            intArrayOf(PackageManager.PERMISSION_GRANTED),
        )
        assertFalse(inFlightCancelledFired)

        // 4. Granted path through onRequestPermissionsResult.
        denyPostNotifications()
        var grantedStatus = -999
        var grantedPerm: NotificationPermission? = null
        host.requestPermission(0L, 103L) { st, p ->
            grantedStatus = st
            grantedPerm = p
        }
        val thirdPrompt = Shadows.shadowOf(activity).lastRequestedPermission
        assertNotNull(thirdPrompt)
        grantPostNotifications()
        host.onRequestPermissionsResult(
            thirdPrompt.requestCode,
            arrayOf(Manifest.permission.POST_NOTIFICATIONS),
            intArrayOf(PackageManager.PERMISSION_GRANTED),
        )
        assertEquals(WireCodec.ModStatus.OK.code, grantedStatus)
        assertEquals(NotificationPermission.Granted, grantedPerm)
        host.dispose()
    }

    @Test
    fun scheduleOrShowChannelsFieldsActionsValidationAndCancellation() {
        val ctx = appContext()
        val nm = notificationManager()
        val nmShadow = Shadows.shadowOf(nm)
        nmShadow.setNotificationsEnabled(true)
        denyPostNotifications()

        val host = AndroidNotificationsHost(ctx, mainExecutor = directExecutor)

        // Channels created automatically on API 26+.
        assertNotNull(nm.getNotificationChannel("nv_notifications_low"))
        assertNotNull(nm.getNotificationChannel("nv_notifications_normal"))
        assertNotNull(nm.getNotificationChannel("nv_notifications_critical"))
        assertNotNull(nm.getNotificationChannel("nv_notifications_silent"))

        // Without POST_NOTIFICATIONS on API 33+, valid request fails with PERMISSION_DENIED.
        assertDirectError(WireCodec.ModStatus.PERMISSION_DENIED) {
            host.scheduleOrShow(
                0L,
                NotificationRequest(
                    id = "denied-id",
                    title = "Blocked",
                    body = "No permission yet",
                    urgency = NotificationUrgency.Normal,
                ),
            )
        }

        grantPostNotifications()

        // Validation rejections: empty id, oversized id, blank title, > MAX actions, bad action ids.
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            host.scheduleOrShow(0L, NotificationRequest(id = "", title = "Title", body = "Body"))
        }
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            host.scheduleOrShow(
                0L,
                NotificationRequest(
                    id = "x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES + 1),
                    title = "Title",
                    body = "Body",
                ),
            )
        }
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            host.scheduleOrShow(0L, NotificationRequest(id = "ok", title = "   ", body = "Body"))
        }
        val invalidActionSets = listOf(
            List(NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS + 1) { button("act-$it", "Act $it") },
            listOf(button("", "Empty id")),
            listOf(button("has space", "Spaced id")),
            listOf(button("bidi\u202Eid", "Bidi id")),
            listOf(button("x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_ID_BYTES + 1), "Long id")),
            listOf(button("dup", "One"), button("dup", "Two")),
            listOf(button("blank", "  \u200B ")),
            listOf(button("long-label", "l".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABEL_BYTES + 1))),
            // Plain buttons must not carry text-input fields.
            listOf(NotificationAction(id = "btn", label = "Btn", inputPlaceholder = "Type")),
            listOf(
                NotificationAction(
                    id = "reply",
                    label = "Reply",
                    kind = NotificationActionKind.TextInput,
                    submitLabel = "s".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABEL_BYTES + 1),
                ),
            ),
        )
        for (actions in invalidActionSets) {
            assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
                host.scheduleOrShow(
                    0L,
                    NotificationRequest(id = "bad-actions", title = "Title", body = "Body", actions = actions),
                )
            }
        }
        assertEquals(0, nmShadow.size())

        // Critical notification with subtitle, tag, and max actions.
        val maxActions = List(NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS) { button("action-$it", "Action $it") }
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "deploy-42",
                title = "Deploy Complete",
                body = "Build #42 is live",
                subtitle = "Production",
                tag = "deployments",
                urgency = NotificationUrgency.Critical,
                silent = false,
                actions = maxActions,
            ),
        )
        val posted = nmShadow.getNotification(
            "deploy-42",
            NativeNotificationsHost.stableNotificationId("deploy-42"),
        )
        assertNotNull(posted)
        assertEquals("nv_notifications_critical", posted.channelId)
        assertEquals("Deploy Complete", posted.extras.getCharSequence(Notification.EXTRA_TITLE))
        assertEquals("Build #42 is live", posted.extras.getCharSequence(Notification.EXTRA_TEXT))
        assertEquals("Production", posted.extras.getCharSequence(Notification.EXTRA_SUB_TEXT))
        assertEquals("deployments", posted.group)
        assertEquals(NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS, posted.actions?.size)
        assertEquals("Action 0", posted.actions[0].title.toString())
        // Each action button's PendingIntent carries its deterministic action id + index.
        for ((i, action) in posted.actions.withIndex()) {
            val saved = Shadows.shadowOf(action.actionIntent).savedIntent
            assertEquals("action-$i", saved.getStringExtra(NotificationActionReceiver.EXTRA_ACTION_ID))
            assertEquals(i, saved.getIntExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, -1))
        }
        val bodyIntent = Shadows.shadowOf(posted.contentIntent).savedIntent
        assertNull(bodyIntent.getStringExtra(NotificationActionReceiver.EXTRA_ACTION_ID))

        // Silent notification selects silent channel regardless of urgency.
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "quiet-1",
                title = "Sync Complete",
                body = "Background sync finished",
                urgency = NotificationUrgency.Critical,
                silent = true,
            ),
        )
        val silentPosted = nmShadow.getNotification(
            "quiet-1",
            NativeNotificationsHost.stableNotificationId("quiet-1"),
        )
        assertNotNull(silentPosted)
        assertEquals("nv_notifications_silent", silentPosted.channelId)

        // Low urgency selects low channel.
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "low-1",
                title = "Heads Up",
                body = "Low priority",
                urgency = NotificationUrgency.Low,
            ),
        )
        assertEquals(
            "nv_notifications_low",
            nmShadow.getNotification("low-1", NativeNotificationsHost.stableNotificationId("low-1")).channelId,
        )

        // cancelNotification removes only the specified id and rejects invalid id.
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) { host.cancelNotification(0L, "") }
        host.cancelNotification(0L, "deploy-42")
        assertNull(nmShadow.getNotification("deploy-42", NativeNotificationsHost.stableNotificationId("deploy-42")))
        assertNotNull(nmShadow.getNotification("quiet-1", NativeNotificationsHost.stableNotificationId("quiet-1")))

        // cancelAll clears remaining notifications.
        host.cancelAll(0L)
        assertEquals(0, nmShadow.size())
        host.dispose()
    }

    @Test
    fun actionReceiverBroadcastsDrainViaPollEventsAndEvictFifoAtPolicyCap() {
        val ctx = appContext()
        val nmShadow = Shadows.shadowOf(notificationManager())
        nmShadow.setNotificationsEnabled(true)
        grantPostNotifications()

        val host = AndroidNotificationsHost(ctx, mainExecutor = directExecutor)
        val receiver = NotificationActionReceiver()

        // Post a notification so action-button click verifies auto-cancellation too.
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "msg-1",
                title = "New Message",
                body = "Tap Reply",
                actions = listOf(button("reply", "Reply"), button("mute", "Mute")),
            ),
        )
        assertEquals(1, nmShadow.size())

        val bodyClick = Intent(NotificationActionReceiver.ACTION_CLICKED).apply {
            putExtra(NotificationActionReceiver.EXTRA_ID, "msg-body")
            putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, NotificationActionReceiver.NO_ACTION_INDEX)
        }
        // The real action-button PendingIntent posted by NativeNotificationsHost.
        val actionClick = Shadows.shadowOf(
            nmShadow.getNotification("msg-1", NativeNotificationsHost.stableNotificationId("msg-1"))
                .actions[1].actionIntent,
        ).savedIntent
        // Out-of-range index and invalid action id are clamped to null on ingress.
        val badActionClick = Intent(NotificationActionReceiver.ACTION_CLICKED).apply {
            putExtra(NotificationActionReceiver.EXTRA_ID, "msg-oob")
            putExtra(NotificationActionReceiver.EXTRA_ACTION_ID, "bad id")
            putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS)
        }
        val badIdClick = Intent(NotificationActionReceiver.ACTION_CLICKED).apply {
            putExtra(NotificationActionReceiver.EXTRA_ID, "msg-badid")
            putExtra(NotificationActionReceiver.EXTRA_ACTION_ID, "bad id")
            putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, 0)
        }
        val dismiss = Intent(NotificationActionReceiver.ACTION_DISMISSED).apply {
            putExtra(NotificationActionReceiver.EXTRA_ID, "msg-2")
        }

        receiver.onReceive(ctx, bodyClick)
        receiver.onReceive(ctx, actionClick)
        receiver.onReceive(ctx, badActionClick)
        receiver.onReceive(ctx, badIdClick)
        receiver.onReceive(ctx, dismiss)

        // Action click cancelled active notification "msg-1".
        assertNull(nmShadow.getNotification("msg-1", NativeNotificationsHost.stableNotificationId("msg-1")))

        val events = host.pollEvents(0L)
        assertEquals(
            listOf(
                NotificationEventRecord(kind = NotificationEventKind.Clicked, id = "msg-body", foreground = true),
                // The posted background button carries its own `foreground = false`.
                NotificationEventRecord(
                    kind = NotificationEventKind.Clicked,
                    id = "msg-1",
                    actionId = "mute",
                    actionIndex = 1,
                ),
                // Hand-built intents without the per-action flag (untracked) default to foreground.
                NotificationEventRecord(kind = NotificationEventKind.Clicked, id = "msg-oob", foreground = true),
                NotificationEventRecord(
                    kind = NotificationEventKind.Clicked, id = "msg-badid", actionIndex = 0, foreground = true,
                ),
                NotificationEventRecord(kind = NotificationEventKind.Dismissed, id = "msg-2"),
            ),
            events,
        )
        // Atomic drain: second poll returns empty list.
        assertTrue(host.pollEvents(0L).isEmpty())

        // Overflow beyond MAX_NOTIFICATION_PENDING_EVENTS evicts oldest in FIFO order.
        val cap = NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_EVENTS
        val overflow = 5
        for (i in 0 until cap + overflow) {
            val intent = Intent(NotificationActionReceiver.ACTION_DISMISSED).apply {
                putExtra(NotificationActionReceiver.EXTRA_ID, "evt-$i")
            }
            receiver.onReceive(ctx, intent)
        }
        val drained = host.pollEvents(0L)
        assertEquals(cap, drained.size)
        assertEquals("evt-$overflow", drained.first().id)
        assertEquals("evt-${cap + overflow - 1}", drained.last().id)
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun wireAndBinRoundTripsForGeneratedNotificationTypes() {
        val req = NotificationRequest(
            id = "wire-1",
            title = "Hello 🚀",
            body = "Line 1\nLine 2",
            subtitle = "Sub",
            tag = "group-a",
            urgency = NotificationUrgency.Critical,
            silent = true,
            url = "app://wire/1",
            actions = listOf(
                NotificationAction(id = "open", label = "Open", foreground = true),
                NotificationAction(
                    id = "reply",
                    label = "Reply",
                    kind = NotificationActionKind.TextInput,
                    inputPlaceholder = "Message",
                    submitLabel = "Send",
                ),
            ),
            data = listOf(NotificationDataEntry(key = "k", value = "v")),
        )
        val wireW = WireCodec.Writer()
        req.encodeWire(wireW)
        val wireR = WireCodec.Reader(wireW.toByteArray())
        val reqFromWire = NotificationRequest.decodeWire(wireR)
        wireR.requireEnd()
        assertEquals(req, reqFromWire)

        val binW = BinWriter()
        req.encodeBin(binW)
        val reqFromBin = NotificationRequest.decodeBin(BinReader(binW.toByteArray()))
        assertEquals(req, reqFromBin)

        val ev = NotificationEventRecord(
            kind = NotificationEventKind.Clicked,
            id = "wire-1",
            actionId = "reply",
            actionIndex = 1,
            replyText = "On my way",
            data = listOf(NotificationDataEntry(key = "k", value = "v")),
            foreground = true,
        )
        val evWireW = WireCodec.Writer()
        ev.encodeWire(evWireW)
        val evWireR = WireCodec.Reader(evWireW.toByteArray())
        val evFromWire = NotificationEventRecord.decodeWire(evWireR)
        evWireR.requireEnd()
        assertEquals(ev, evFromWire)

        val evBinW = BinWriter()
        ev.encodeBin(evBinW)
        val evFromBin = NotificationEventRecord.decodeBin(BinReader(evBinW.toByteArray()))
        assertEquals(ev, evFromBin)
    }

    @Test
    fun defaultMainLooperHandlerDispatchAndDisposeWithInFlightRequestPermission() {
        val ctx = appContext()
        Shadows.shadowOf(notificationManager()).setNotificationsEnabled(true)
        denyPostNotifications()

        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        // Default `mainExecutor = null` exercises real Handler(Looper.getMainLooper()) dispatch.
        val host = AndroidNotificationsHost(ctx, activity = activity)

        var fired = false
        val bgThread = Thread {
            host.requestPermission(0L, 501L) { _, _ -> fired = true }
        }
        bgThread.start()
        bgThread.join()

        // Not run yet until main looper drains the posted runnable.
        assertNull(Shadows.shadowOf(activity).lastRequestedPermission)
        Shadows.shadowOf(Looper.getMainLooper()).idle()

        val prompt = Shadows.shadowOf(activity).lastRequestedPermission
        assertNotNull(prompt)

        // Disposing while requestPermission is in flight suppresses late onRequestPermissionsResult.
        host.dispose()
        grantPostNotifications()
        host.onRequestPermissionsResult(
            prompt.requestCode,
            arrayOf(Manifest.permission.POST_NOTIFICATIONS),
            intArrayOf(PackageManager.PERMISSION_GRANTED),
        )
        assertFalse(fired)
    }

    @Test
    fun directFfiNotificationsHostRegistrationAndContractValidationParity() {
        val ctx = appContext()
        val nmShadow = Shadows.shadowOf(notificationManager())
        nmShadow.setNotificationsEnabled(true)
        grantPostNotifications()

        val host = AndroidNotificationsHost(ctx, mainExecutor = directExecutor)
        val reg = NotificationsHostRegistration(host)

        // Direct-FFI checkPermission returns OK + Granted (2).
        val permR = WireCodec.Reader(reg._nvDispatchCheckPermission(0L))
        assertEquals(WireCodec.ModStatus.OK.code, permR.readI32())
        assertEquals(NotificationPermission.Granted.rawValue, permR.readU8())
        permR.requireEnd()

        // Direct-FFI scheduleOrShow sanitizes control/Bidi chars and normalizes blank subtitle.
        val dirtyReq = NotificationRequest(
            id = "direct-1",
            title = "Hi\u0007\u202EWorld",
            body = "L1\n\tL2\u0001",
            subtitle = "   \u200B  ",
            tag = "grp-1",
            urgency = NotificationUrgency.Normal,
            silent = false,
            actions = listOf(button("go", "Go\u0008Now")),
        )
        val w = WireCodec.Writer()
        dirtyReq.encodeWire(w)
        val showR = WireCodec.Reader(reg._nvDispatchScheduleOrShow(0L, w.toByteArray()))
        assertEquals(WireCodec.ModStatus.OK.code, showR.readI32())
        showR.requireEnd()

        val posted = nmShadow.getNotification("direct-1", NativeNotificationsHost.stableNotificationId("direct-1"))
        assertNotNull(posted)
        assertEquals("HiWorld", posted.extras.getCharSequence(Notification.EXTRA_TITLE))
        assertEquals("L1\n\tL2", posted.extras.getCharSequence(Notification.EXTRA_TEXT))
        assertNull(posted.extras.getCharSequence(Notification.EXTRA_SUB_TEXT))
        assertEquals("GoNow", posted.actions[0].title.toString())

        // Invalid Bidi ID and oversized body rejected with INVALID_ARG; invalid event IDs filtered on ingress.
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            host.scheduleOrShow(0L, NotificationRequest(id = "bidi\u202Eid", title = "Hi", body = "Body"))
        }
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            host.scheduleOrShow(
                0L,
                NotificationRequest(
                    id = "ok",
                    title = "Hi",
                    body = "b".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_BODY_BYTES + 1),
                ),
            )
        }
        NotificationEvents.dispatch(NativeNotificationsHost.EVENT_CLICKED, "bad id", "go", 0, null, null, null, false, false)
        NotificationEvents.dispatch(NativeNotificationsHost.EVENT_DISMISSED, "direct-1", "go", 2, null, "app://x", null, false, true)

        val pollR = WireCodec.Reader(reg._nvDispatchPollEvents(0L))
        assertEquals(WireCodec.ModStatus.OK.code, pollR.readI32())
        assertEquals(1, pollR.readU32())
        val polledEv = NotificationEventRecord.decodeWire(pollR)
        pollR.requireEnd()
        assertEquals("direct-1", polledEv.id)
        assertEquals(NotificationEventKind.Dismissed, polledEv.kind)
        assertNull(polledEv.actionIndex)
        assertNull(polledEv.actionId)
        assertFalse("dismissals are never foreground", polledEv.foreground)

        val cancelR = WireCodec.Reader(reg._nvDispatchCancelNotification(0L, "direct-1"))
        assertEquals(WireCodec.ModStatus.OK.code, cancelR.readI32())
        cancelR.requireEnd()
        assertEquals(0, nmShadow.size())

        val cancelAllR = WireCodec.Reader(reg._nvDispatchCancelAll(0L))
        assertEquals(WireCodec.ModStatus.OK.code, cancelAllR.readI32())
        cancelAllR.requireEnd()
        host.dispose()
    }

    @Test
    fun capabilitiesReportAndroidFeatureSetAndPushTransport() {
        val host = AndroidNotificationsHost(appContext(), mainExecutor = directExecutor)
        val caps = host.capabilities(0L)
        assertTrue(caps.supportsScheduling)
        assertTrue(caps.supportsRepeatingSchedule)
        assertTrue(caps.supportsActionButtons)
        assertTrue(caps.supportsInlineReply)
        assertTrue(caps.supportsChannels)
        assertTrue(caps.supportsAttachments)
        assertTrue(caps.supportsAppBadge)
        assertTrue(caps.supportsForegroundPolicy)
        assertFalse(caps.supportsSandboxedPortal)
        assertEquals(NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS, caps.maxActions)
        assertEquals(1, caps.maxAttachments)
        // Zero-Firebase core: no transport until an app installs a PushTokenProvider.
        assertFalse(caps.supportsRemotePush)
        assertFalse(caps.supportsSilentPush)
        assertEquals(PushTransportKind.None, caps.pushTransport)
        assertNull(host.currentPushRegistration(0L))
        assertTrue(host.pollPushMessages(0L).isEmpty())

        var regStatus = 0
        var reg: PushRegistration? = PushRegistration()
        host.registerPush(0L, 1L, PushRegisterConfig()) { status, value ->
            regStatus = status
            reg = value
        }
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, regStatus)
        assertNull(reg)
        var unregStatus = 0
        host.unregisterPush(0L, 2L) { unregStatus = it }
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, unregStatus)

        NativeNotificationsHost.setPushTokenProvider(FakePushProvider(PushTransportKind.UnifiedPush.rawValue))
        val pushCaps = host.capabilities(0L)
        assertTrue(pushCaps.supportsRemotePush)
        assertTrue(pushCaps.supportsSilentPush)
        assertEquals(PushTransportKind.UnifiedPush, pushCaps.pushTransport)

        // Direct-FFI dispatch of capabilities encodes the same 16-byte POD.
        val capsR = WireCodec.Reader(NotificationsHostRegistration(host)._nvDispatchCapabilities(0L))
        assertEquals(WireCodec.ModStatus.OK.code, capsR.readI32())
        host.dispose()
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.N])
    fun api24PostsWithPriorityAndTreatsChannelsAsNoOps() {
        val nmShadow = Shadows.shadowOf(notificationManager())
        nmShadow.setNotificationsEnabled(true)
        val host = AndroidNotificationsHost(appContext(), mainExecutor = directExecutor)
        assertFalse(host.capabilities(0L).supportsChannels)
        host.upsertChannel(0L, NotificationChannelSpec(id = "chat", name = "Chat"))
        host.deleteChannel(0L, "chat")
        host.scheduleOrShow(
            0L,
            NotificationRequest(id = "old-1", title = "Legacy", body = "API 24", urgency = NotificationUrgency.Critical),
        )
        @Suppress("DEPRECATION")
        assertEquals(
            Notification.PRIORITY_HIGH,
            nmShadow.getNotification("old-1", NativeNotificationsHost.stableNotificationId("old-1")).priority,
        )
        host.dispose()
    }
}
