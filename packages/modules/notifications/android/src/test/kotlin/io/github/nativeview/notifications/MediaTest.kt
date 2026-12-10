package io.github.nativeview.notifications

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.graphics.Bitmap
import android.graphics.drawable.Icon
import android.os.Build
import android.os.TransactionTooLargeException
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationAttachment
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
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowNotificationManager
import java.io.File
import java.util.concurrent.Executor

/** Rejects any notification carrying a big picture, like a Binder transaction that is too large. */
@Implements(NotificationManager::class)
class OversizeRejectingNotificationManager : ShadowNotificationManager() {
    @Implementation
    override fun notify(tag: String?, id: Int, notification: Notification) {
        if (notification.extras.containsKey(Notification.EXTRA_PICTURE_ICON) ||
            notification.extras.containsKey(Notification.EXTRA_PICTURE)
        ) {
            throw RuntimeException(TransactionTooLargeException("data parcel size 4194304 bytes"))
        }
        super.notify(tag, id, notification)
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class MediaTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }

    @Before
    fun setUp() {
        resetNotificationState(app)
        app.grantPostNotifications()
    }

    @After
    fun tearDown() = resetNotificationState(app)

    /** A noisy (poorly compressible) image so payload bounds are really exercised. */
    private fun writeImage(dir: File, name: String, w: Int, h: Int): File {
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val rnd = java.util.Random(7)
        val row = IntArray(w)
        for (y in 0 until h) {
            for (x in 0 until w) row[x] = rnd.nextInt() or 0xFF000000.toInt()
            bmp.setPixels(row, 0, w, 0, y, w, 1)
        }
        dir.mkdirs()
        return File(dir, name).also { f -> f.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) } }
    }

    private fun show(host: AndroidNotificationsHost, id: String, uri: String) = host.scheduleOrShow(
        0L,
        NotificationRequest(id = id, title = "T", body = "B $id", attachments = listOf(NotificationAttachment(uri = uri))),
    )

    private fun template(id: String) = app.posted(id)!!.extras.getString(Notification.EXTRA_TEMPLATE)

    @Test
    fun api31PlusSendsCompressedBoundedPictureAndSmallLargeIcon() {
        val file = writeImage(app.filesDir, "huge.png", 3000, 1500)
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        show(host, "pic", "file://${file.absolutePath}")
        val n = app.posted("pic")!!
        assertEquals(Notification.BigPictureStyle::class.java.name, template("pic"))
        @Suppress("DEPRECATION")
        val icon = n.extras.getParcelable<Icon>(Notification.EXTRA_PICTURE_ICON)!!
        assertEquals("compressed data icon, not a raw bitmap", Icon.TYPE_DATA, icon.type)
        assertEquals("B pic", n.extras.getCharSequence(Notification.EXTRA_SUMMARY_TEXT).toString())
        assertNotNull(n.getLargeIcon())

        val uri = "file://${file.absolutePath}"
        val full = NotificationMedia.decodeBounded(app, uri, NotificationMedia.MAX_PICTURE_PX, Int.MAX_VALUE)!!
        assertEquals("3000 / 4 (power-of-two sample, full image never allocated)", 750, full.width)
        val data = NotificationMedia.compress(full, NotificationMedia.MAX_PICTURE_BYTES)!!
        assertTrue(data.size <= NotificationMedia.MAX_PICTURE_BYTES)
        val tiny = NotificationMedia.compress(full, 8 * 1024)
        assertTrue("shrinks until it fits", tiny == null || tiny.size <= 8 * 1024)
        assertFalse("caller-owned source is not recycled", full.isRecycled)

        val largeIcon = NotificationMedia.decodeBounded(
            app, uri, NotificationMedia.MAX_LARGE_ICON_PX, NotificationMedia.MAX_LARGE_ICON_BYTES,
        )!!
        assertTrue(maxOf(largeIcon.width, largeIcon.height) <= NotificationMedia.MAX_LARGE_ICON_PX)
        assertTrue(largeIcon.byteCount <= NotificationMedia.MAX_LARGE_ICON_BYTES)
        host.dispose()
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.R])
    fun preApi31BitmapPictureStaysWithinByteBudget() {
        val file = writeImage(app.filesDir, "wide.png", 2400, 1800)
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        show(host, "legacy", "file://${file.absolutePath}")
        @Suppress("DEPRECATION")
        val picture = app.posted("legacy")!!.extras.getParcelable<Bitmap>(Notification.EXTRA_PICTURE)!!
        assertTrue(picture.byteCount <= NotificationMedia.MAX_LEGACY_PICTURE_BYTES)
        assertTrue(maxOf(picture.width, picture.height) <= NotificationMedia.MAX_LEGACY_PICTURE_PX)
        host.dispose()
    }

    @Test
    @Config(shadows = [OversizeRejectingNotificationManager::class])
    fun binderRejectionRetriesWithoutMediaInsteadOfCrashing() {
        val file = writeImage(app.filesDir, "pic.png", 800, 600)
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        show(host, "fallback", "file://${file.absolutePath}")
        assertEquals(Notification.BigTextStyle::class.java.name, template("fallback"))
        assertEquals("T", app.posted("fallback")!!.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        host.dispose()
    }

    @Test
    fun attachmentsAreConfinedToAppStorageAndAssets() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val inCache = writeImage(app.cacheDir, "ok.png", 64, 64)
        show(host, "cache", "file://${inCache.absolutePath}")
        assertEquals(Notification.BigPictureStyle::class.java.name, template("cache"))

        val outside = writeImage(File(System.getProperty("java.io.tmpdir"), "nv-outside-${System.nanoTime()}"), "x.png", 64, 64)
        val empty = File(app.filesDir, "empty.png").apply { writeBytes(ByteArray(0)) }
        val rejected = listOf(
            "file://${outside.absolutePath}",
            "file://${app.filesDir.absolutePath}/../../../${outside.absolutePath.trimStart('/')}",
            "file://evil.example${inCache.absolutePath}",
            "file://${empty.absolutePath}",
            "file://${app.filesDir.absolutePath}",
            "asset://../secrets.png",
            "asset:///img/../../x.png",
            "https://example.com/remote.png",
        )
        for ((i, uri) in rejected.withIndex()) {
            show(host, "rejected-$i", uri)
            assertEquals(uri, Notification.BigTextStyle::class.java.name, template("rejected-$i"))
            assertNull(uri, NotificationMedia.open(app, uri))
        }
        outside.delete()
        host.dispose()
    }

    @Test
    fun attachmentUriPolicyMatchesRust() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val invalid = listOf(
            "file://", "file:///", "asset://", "https://", "https:///foo", "https://?q=1", "https://#x",
            " file:///a.png", "file:///a.png ", " https://a.com/x", "https://a.com/x\u3000",
            "data:image/png;base64,AA", "ftp://x/y.png", "javascript:alert(1)",
        )
        for (uri in invalid) {
            assertFalse(uri, NotificationValidator.isValidAttachment(NotificationContent.Attachment(uri, 0, null)))
            assertDirectError(WireCodec.ModStatus.INVALID_ARG) { show(host, "bad", uri) }
        }
        for (uri in listOf("file:///a.png", "asset://img/a.png", "asset:///img/a.png", "https://a.com", "https://a.com/x?y")) {
            assertTrue(uri, NotificationValidator.isValidAttachment(NotificationContent.Attachment(uri, 0, null)))
        }
        val cap = NvNotificationsPolicy.MAX_NOTIFICATION_MIME_TYPE_BYTES
        for ((mime, ok) in listOf("image/png" to true, "m".repeat(cap) to true, "m".repeat(cap + 1) to false, "" to false, "   " to false, "\u200B" to false)) {
            assertEquals(mime, ok, NotificationValidator.isValidAttachment(NotificationContent.Attachment("file:///a.png", 0, mime)))
        }
        for (url in listOf(" javascript:alert(1)", " vbscript:x", "\u3000javascript:x", "myapp://x ", "   ")) {
            assertFalse(url, NotificationValidator.isValidUrl(url))
        }
        assertTrue(NotificationValidator.isValidUrl("myapp://inbox/1"))
        host.dispose()
    }
}
