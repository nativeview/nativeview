package io.github.nativeview.securestore

import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.SecureStoreClient
import io.github.nativeview.hybrid.SecureStoreDirectConstants
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class SecureStoreClientTest {
    @After
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    private class EphemeralKeyProvider : SecureStoreKeyProvider {
        private val key: SecretKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        override fun getOrCreateAesKey(): SecretKey = key
    }

    private class MockSecureStoreTransport : NvTransport {
        private val map = LinkedHashMap<Pair<String, String>, ByteArray>()

        override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
            val r = WireCodec.Reader(request)
            val svc = r.readStr()
            val acct = r.readStr()
            if (svc.isEmpty() || acct.isEmpty() || svc.contains('\u0000') || acct.contains('\u0000')) {
                throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid key")
            }
            return when (methodId) {
                SecureStoreDirectConstants.METHOD_GET -> {
                    r.requireEnd()
                    val v = map[svc to acct] ?: return byteArrayOf(0)
                    byteArrayOf(1) + v
                }
                SecureStoreDirectConstants.METHOD_SET -> {
                    val sec = r.readBytes()
                    r.requireEnd()
                    map[svc to acct] = sec.copyOf()
                    ByteArray(0)
                }
                SecureStoreDirectConstants.METHOD_DELETE -> {
                    r.requireEnd()
                    byteArrayOf(if (map.remove(svc to acct) != null) 1 else 0)
                }
                else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown")
            }
        }

        override fun invokeAsync(
            serviceId: Int,
            methodId: Int,
            request: ByteArray,
            onDone: NvTransport.Completion,
        ): NvTransport.CancelHandle {
            onDone.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return NvTransport.CancelHandle {}
        }

        override fun subscribeEvents(
            serviceId: Int,
            listener: NvTransport.EventListener,
        ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
    }

    @Test
    fun inProcessAndDefaultRegistryClientUsesAndroidSecureStoreHostAesGcm() {
        val ctx = ApplicationProvider.getApplicationContext<android.content.Context>()
        val dir = File(ctx.cacheDir, "secure_store_client_test_${System.nanoTime()}")
        try {
            val host = AndroidSecureStoreHost(ctx, keyProvider = EphemeralKeyProvider(), storeDir = dir)
            NvServiceRegistry.registerProvider(SecureStoreDirectConstants.SERVICE_ID, host)

            val client = SecureStoreClient()
            assertNull(client.get("com.example.app", "token"))
            val bin = byteArrayOf(0x00, 0x01, 0x7F, 0xFF.toByte(), 0x42)
            client.set("com.example.app", "token", bin)
            assertArrayEquals(bin, client.get("com.example.app", "token"))

            client.set("com.example.app", "empty", ByteArray(0))
            assertArrayEquals(ByteArray(0), client.get("com.example.app", "empty"))

            try {
                client.get("", "token")
                fail("expected INVALID_ARG")
            } catch (e: WireCodec.DirectException) {
                assertTrue(e.statusCode() == WireCodec.ModStatus.INVALID_ARG.code)
            }

            assertTrue(client.delete("com.example.app", "token"))
            assertFalse(client.delete("com.example.app", "token"))
            assertNull(client.get("com.example.app", "token"))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun mockTransportClientRoundTripsSecretsAndValidation() {
        val client = SecureStoreClient(MockSecureStoreTransport())
        assertNull(client.get("com.example.app", "token"))
        val bin = byteArrayOf(0x00, 0x7F, 0xFE.toByte())
        client.set("com.example.app", "token", bin)
        assertArrayEquals(bin, client.get("com.example.app", "token"))

        try {
            client.set("com.example.app", "", bin)
            fail("expected INVALID_ARG")
        } catch (e: DirectException) {
            assertTrue(e.statusCode() == WireCodec.ModStatus.INVALID_ARG.code)
        }

        assertTrue(client.delete("com.example.app", "token"))
        assertFalse(client.delete("com.example.app", "token"))
    }
}
