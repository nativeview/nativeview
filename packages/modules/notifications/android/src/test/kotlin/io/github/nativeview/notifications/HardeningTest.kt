package io.github.nativeview.notifications

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationTrigger
import io.github.nativeview.hybrid.NotificationTriggerKind
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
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
import java.util.concurrent.CyclicBarrier
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicInteger

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class HardeningTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }

    @Before
    fun setUp() {
        resetNotificationState(app)
        app.grantPostNotifications()
    }

    @After
    fun tearDown() = resetNotificationState(app)

    private fun postChat(host: AndroidNotificationsHost, id: String = "chat-1") = host.scheduleOrShow(
        0L,
        NotificationRequest(
            id = id,
            title = "Ada",
            body = "Hi",
            url = "myapp://chat/ada",
            data = listOf(NotificationDataEntry(key = "thread", value = "ada")),
            actions = listOf(NotificationAction(id = "open", label = "Open", foreground = true)),
        ),
    )

    private fun bodyIntent(id: String = "chat-1"): Intent =
        Intent(Shadows.shadowOf(app.posted(id)!!.contentIntent).savedIntent)

    @Test
    fun forgedLaunchIntentsAreRejected() {
        app.registerLauncherActivity()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        postChat(host)
        val genuine = bodyIntent()
        assertEquals("never equals the MAIN/LAUNCHER task root", NotificationActionReceiver.ACTION_LAUNCH, genuine.action)
        assertFalse(genuine.hasCategory(Intent.CATEGORY_LAUNCHER))
        assertNotNull(genuine.getByteArrayExtra(NotificationActionReceiver.EXTRA_AUTH))
        val foregroundAction = Intent(Shadows.shadowOf(app.posted("chat-1")!!.actions[0].actionIntent).savedIntent)
        assertTrue(foregroundAction.getBooleanExtra(NotificationActionReceiver.EXTRA_FOREGROUND, false))

        fun forged(block: Intent.() -> Unit) = Intent(genuine).apply(block)
        val attempts = listOf(
            // Hand-built intent from another app: launch marker without any MAC.
            Intent(Intent.ACTION_MAIN)
                .putExtra(NotificationActionReceiver.EXTRA_LAUNCH, true)
                .putExtra(NotificationActionReceiver.EXTRA_ID, "chat-1")
                .putExtra(NotificationActionReceiver.EXTRA_NONCE, 42L),
            forged { removeExtra(NotificationActionReceiver.EXTRA_AUTH) },
            forged { putExtra(NotificationActionReceiver.EXTRA_AUTH, ByteArray(32)) },
            forged { putExtra(NotificationActionReceiver.EXTRA_URL, "myapp://evil") },
            forged { putExtra(NotificationActionReceiver.EXTRA_ID, "other") },
            forged { putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, 0) },
            forged { putExtra(NotificationActionReceiver.EXTRA_DATA_VALUES, arrayOf("mallory")) },
            forged { putExtra(NotificationActionReceiver.EXTRA_IS_REMOTE, true) },
            forged { putExtra(NotificationActionReceiver.EXTRA_NONCE, 0L) },
            forged { putExtra(NotificationActionReceiver.EXTRA_FOREGROUND, false) },
            // A foreground action's launch intent re-labelled as a background press.
            Intent(foregroundAction).putExtra(NotificationActionReceiver.EXTRA_FOREGROUND, false),
        )
        for ((i, attempt) in attempts.withIndex()) {
            assertFalse("attempt $i", host.handleLaunchIntent(attempt))
            assertFalse("MAC stripped from attempt $i", attempt.hasExtra(NotificationActionReceiver.EXTRA_AUTH))
        }
        assertTrue(host.pollEvents(0L).isEmpty())

        val accepted = Intent(genuine)
        assertTrue(host.handleLaunchIntent(accepted))
        assertFalse("auth extra is stripped once verified", accepted.hasExtra(NotificationActionReceiver.EXTRA_AUTH))
        assertEquals("myapp://chat/ada", host.pollEvents(0L).single().url)
        assertTrue("the untampered action intent still verifies", host.handleLaunchIntent(Intent(foregroundAction)))
        assertTrue(host.pollEvents(0L).single().foreground)
        host.dispose()
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.N])
    fun api24LaunchIntentsAreDistinctFromTaskRootAndDedupe() {
        app.registerLauncherActivity()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        postChat(host)
        val intent = bodyIntent()
        assertEquals(NotificationActionReceiver.ACTION_LAUNCH, intent.action)
        assertFalse(intent.filterEquals(app.packageManager.getLaunchIntentForPackage(app.packageName)))
        assertTrue(host.handleLaunchIntent(Intent(intent)))
        assertFalse(host.handleLaunchIntent(Intent(intent)))
        host.dispose()
    }

    @Test
    fun throwingListenerNeitherBreaksFanOutNorLaunchHandling() {
        app.registerLauncherActivity()
        val bad = NativeNotificationsHost(app)
        bad.setListener(NotificationEvents.Listener { throw IllegalStateException("app bug") })
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val seen = AtomicInteger()
        host.setListener(NotificationEvents.Listener { seen.incrementAndGet() })
        postChat(host)
        val open = Intent(Shadows.shadowOf(app.posted("chat-1")!!.actions[0].actionIntent).savedIntent)
        assertTrue(host.handleLaunchIntent(open))
        assertEquals(1, seen.get())
        assertNull("foreground action still dismissed the notification", app.posted("chat-1"))
        bad.dispose()
        host.dispose()
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.S_V2])
    fun supersedingPermissionRequestOnSameIdAlwaysCompletes() {
        // API 32 completes synchronously inside the executor, so two threads racing on one requestId
        // exercise the claim. The later request must never lose its entry to the earlier one.
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        repeat(300) { round ->
            val completions = AtomicInteger()
            val barrier = CyclicBarrier(2)
            val threads = List(2) {
                Thread {
                    barrier.await()
                    host.requestPermission(0L, 1_000L + round) { st, perm ->
                        assertEquals(WireCodec.ModStatus.OK.code, st)
                        assertEquals(NotificationPermission.Granted, perm)
                        completions.incrementAndGet()
                    }
                }
            }
            threads.forEach(Thread::start)
            threads.forEach { it.join(5_000) }
            assertTrue("round $round: at least the superseding request completes", completions.get() >= 1)
        }
        host.dispose()
    }

    @Test
    fun disposeRacesNeitherPromptNorLeakTheEventSink() {
        Shadows.shadowOf(app).denyPermissions(android.Manifest.permission.POST_NOTIFICATIONS)
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()

        val native = NativeNotificationsHost(app)
        native.dispose()
        var fired = false
        assertEquals(NativeNotificationsHost.STATUS_CANCELLED, native.requestPermission(activity, 7) { fired = true })
        assertNull("no prompt after dispose", Shadows.shadowOf(activity).lastRequestedPermission)
        assertFalse(fired)

        val host = AndroidNotificationsHost(app, activity = activity, mainExecutor = direct)
        // Probe: an attached sink emits through JNI, which is not loaded in unit tests.
        host.attachEventSink(1L)
        var linked = false
        try {
            NotificationEvents.dispatch(NativeNotificationsHost.EVENT_DISMISSED, "probe", null, null, null, null, null, false, false)
        } catch (e: UnsatisfiedLinkError) {
            linked = true
        }
        assertTrue("sink listener is registered while attached", linked)
        host.dispose()
        host.attachEventSink(1L)
        NotificationEvents.dispatch(NativeNotificationsHost.EVENT_DISMISSED, "after", null, null, null, null, null, false, false)

        var status = 0
        host.requestPermission(0L, 9L) { st, _ -> status = st }
        assertEquals(WireCodec.ModStatus.CANCELLED.code, status)
        var pushStatus = 0
        host.unregisterPush(0L, 10L) { pushStatus = it }
        assertEquals(WireCodec.ModStatus.CANCELLED.code, pushStatus)
    }

    @Test
    fun pushCompletesOnceWithTheCapturedProvidersTransport() {
        val fcm = FakePushProvider(PushTransportKind.Fcm.rawValue, deferred = true, nextToken = "fcm-1")
        NativeNotificationsHost.setPushTokenProvider(fcm)
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val results = ArrayList<PushRegistration?>()
        host.registerPush(0L, 1L, PushRegisterConfig()) { _, r -> results.add(r) }
        // The app swaps transports before FCM answers; the answer still belongs to FCM.
        NativeNotificationsHost.setPushTokenProvider(FakePushProvider(PushTransportKind.UnifiedPush.rawValue))
        val cb = fcm.pendingRegisters.single()
        cb.onComplete(NativeNotificationsHost.STATUS_OK, "fcm-1")
        cb.onComplete(NativeNotificationsHost.STATUS_OK, "fcm-2")
        assertEquals(listOf(PushRegistration(transport = PushTransportKind.Fcm, token = "fcm-1")), results)
        assertEquals(PushRegistration(transport = PushTransportKind.Fcm, token = "fcm-1"), host.currentPushRegistration(0L))

        var status = 0
        host.registerPush(0L, 2L, PushRegisterConfig(serviceWorkerPath = " javascript:x")) { st, _ -> status = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, status)
        host.registerPush(0L, 3L, PushRegisterConfig(vapidPublicKey = "  ")) { st, _ -> status = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, status)
        host.dispose()
    }

    @Test
    fun unknownChannelIsRejectedBeforeTouchingExistingSchedules() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "x",
                title = "Later",
                body = "",
                trigger = NotificationTrigger(kind = NotificationTriggerKind.DelaySeconds, valueI64 = 600),
            ),
        )
        assertDirectError(WireCodec.ModStatus.NOT_FOUND) {
            host.scheduleOrShow(0L, NotificationRequest(id = "x", title = "Now", body = "", channelId = "missing"))
        }
        assertEquals(listOf("x"), host.listPending(0L).map { it.id })
        host.dispose()
    }
}
