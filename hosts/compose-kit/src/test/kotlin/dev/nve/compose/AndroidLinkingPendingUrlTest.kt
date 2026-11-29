package dev.nve.compose

import android.app.Application
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.test.core.app.ApplicationProvider
import dev.nve.host.WireCodec
import dev.nve.linking.AndroidLinkingHost
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Loss-free `take_pending_url()` queue + Activity launch-intent replay guard. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AndroidLinkingPendingUrlTest {
    private val app: Application
        get() = ApplicationProvider.getApplicationContext()

    private fun view(url: String) = Intent(Intent.ACTION_VIEW, Uri.parse(url))

    /** Packs `(surface_id, reload_gen)` like `NveSurfaceToken` crossing JNI. */
    private fun token(surfaceId: Int, reloadGen: Int = 0): Long =
        (surfaceId.toLong() and 0xFFFF_FFFFL) or (reloadGen.toLong() shl 32)

    @Test
    fun pendingQueueIsFifoLossFreeSurfaceScopedAndBounded() {
        val pushed = ArrayList<Pair<Long, String>>()
        val host = AndroidLinkingHost(
            context = app,
            initialIntent = view("nve://launch/1"),
            urlEmitter = { tok, url ->
                pushed.add(tok to url)
                WireCodec.ModStatus.OK.code
            },
        )

        // Cold start: the launch URL is queued before any surface binds and delivered exactly once.
        assertEquals("nve://launch/1", host.takePendingUrl(token(1)))
        assertNull(host.takePendingUrl(token(1)))
        assertEquals("nve://launch/1", host.initialUrl(0L))

        // URLs received while unbound keep FIFO order; targeted entries only reach their surface.
        assertEquals(WireCodec.ModStatus.OK.code, host.handleIncomingUrl("nve://for-2", token(2)))
        assertEquals(WireCodec.ModStatus.OK.code, host.onNewIntent(view("  nve://any ")))
        assertEquals(WireCodec.ModStatus.OK.code, host.handleIncomingUrl("nve://for-1", token(1, 5)))
        assertEquals(listOf(token(2) to "nve://for-2", 0L to "nve://any", token(1, 5) to "nve://for-1"), pushed)
        assertEquals("nve://any", host.takePendingUrl(token(1, 9)))
        assertEquals("nve://for-1", host.takePendingUrl(token(1)))
        assertNull(host.takePendingUrl(token(1)))
        assertEquals("nve://for-2", host.takePendingUrl(token(2, 7)))
        assertNull(host.takePendingUrl(0L))

        // Invalid URLs are rejected and never queued.
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, host.handleIncomingUrl("not a url"))
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, host.handleIncomingUrl(""))
        host.setInitialUrl("bad\nurl")
        assertNull(host.takePendingUrl(0L))

        // Overflow evicts the oldest; a bounded drain returns exactly the newest entries.
        val cap = AndroidLinkingHost.MAX_PENDING_URLS
        val total = cap + 3
        for (i in 0 until total) host.handleIncomingUrl("nve://burst/$i")
        val drained = generateSequence { host.takePendingUrl(token(1)) }.take(cap + 1).toList()
        assertEquals((total - cap until total).map { "nve://burst/$it" }, drained)
    }

    @Test
    fun launchIntentGuardSuppressesRecreationAndRecentsReplays() {
        val launch = view("nve://launch")
        val consumed = Bundle().apply { putBoolean(NveHostActivity.KEY_LAUNCH_URL_CONSUMED, true) }
        assertSame(launch, NveHostActivity.resolveLaunchIntent(launch, null))
        assertSame(launch, NveHostActivity.resolveLaunchIntent(launch, Bundle()))
        assertNull(NveHostActivity.resolveLaunchIntent(null, null))
        assertNull(NveHostActivity.resolveLaunchIntent(launch, consumed))
        val fromRecents = Intent(launch).addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        assertNull(NveHostActivity.resolveLaunchIntent(fromRecents, null))

        val first = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val recreated = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val second = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val lease1 = NveAndroidDirectHosts.acquireForActivity(first.get(), launch)
        assertEquals("nve://launch", lease1.hosts.linking.takePendingUrl(token(1)))

        // Rotation / process-death recreation reuses the shared container without replaying.
        val lease2 = NveAndroidDirectHosts.acquireForActivity(
            recreated.get(),
            NveHostActivity.resolveLaunchIntent(launch, consumed),
        )
        assertSame(lease1.hosts, lease2.hosts)
        assertNull(lease2.hosts.linking.takePendingUrl(token(1)))

        // A genuine second Activity launch still forwards its deep link exactly once.
        val lease3 = NveAndroidDirectHosts.acquireForActivity(second.get(), view("nve://second"))
        assertEquals("nve://second", lease3.hosts.linking.takePendingUrl(token(1)))
        assertNull(lease3.hosts.linking.takePendingUrl(token(1)))

        lease3.close()
        lease2.close()
        lease1.close()
        second.destroy()
        recreated.destroy()
        first.destroy()
    }
}
