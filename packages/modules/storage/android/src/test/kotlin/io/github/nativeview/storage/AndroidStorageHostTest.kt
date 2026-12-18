package io.github.nativeview.storage

import android.content.Context
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.StorageDirectConstants
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.nio.charset.StandardCharsets
import java.util.UUID

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AndroidStorageHostTest {

    private fun utf8(s: String): ByteArray = s.toByteArray(StandardCharsets.UTF_8)

    @Test
    fun crudPrefixBatchIsolationAndReloadPersistence() {
        val context = RuntimeEnvironment.getApplication()
        val prefsName = "nv_storage_test_${UUID.randomUUID()}"
        val host = AndroidStorageHost(context, prefsName = prefsName)
        try {
            assertTrue(StorageDirectConstants.SERVICE_ID >= 0x10000000)
            assertEquals(1, StorageDirectConstants.METHOD_GET)
            assertEquals(2, StorageDirectConstants.METHOD_PUT)
            assertEquals(3, StorageDirectConstants.METHOD_DELETE)

            val ns = "showcase_kv"
            assertNull(host.get(ns, utf8("missing")))
            assertFalse(host.delete(ns, utf8("missing")))

            host.put(ns, utf8("theme_pref"), utf8("dark-ocean"))
            host.put(ns, utf8("draft_note"), utf8("Offline draft — café 🚀"))
            host.put(ns, utf8("binary_key"), byteArrayOf(0x00, 0x01, 0x7F, 0x80.toByte(), 0xFF.toByte()))
            host.put(ns, utf8("empty_val"), ByteArray(0))

            assertArrayEquals(utf8("dark-ocean"), host.get(ns, utf8("theme_pref")))
            assertArrayEquals(utf8("Offline draft — café 🚀"), host.get(ns, utf8("draft_note")))
            assertArrayEquals(byteArrayOf(0x00, 0x01, 0x7F, 0x80.toByte(), 0xFF.toByte()), host.get(ns, utf8("binary_key")))
            assertArrayEquals(ByteArray(0), host.get(ns, utf8("empty_val")))

            val prefixed = host.scanPrefix(ns, utf8("draft"), 16)
            assertEquals(1, prefixed.size)
            assertArrayEquals(utf8("draft_note"), prefixed[0].key)

            // Namespace isolation.
            host.put("other_ns", utf8("theme_pref"), utf8("light-sand"))
            assertArrayEquals(utf8("dark-ocean"), host.get(ns, utf8("theme_pref")))

            // Reload via fresh host instance against the exact same SharedPreferences file.
            val reloaded = AndroidStorageHost(context, prefsName = prefsName)
            assertArrayEquals(utf8("Offline draft — café 🚀"), reloaded.get(ns, utf8("draft_note")))
            assertEquals(4, reloaded.listKeys(ns).size)

            // Atomic batch update.
            reloaded.commitBatch(
                ns,
                listOf(
                    StorageWriteOp.Put(utf8("theme_pref"), utf8("high-contrast")),
                    StorageWriteOp.Delete(utf8("empty_val")),
                ),
            )
            assertArrayEquals(utf8("high-contrast"), reloaded.get(ns, utf8("theme_pref")))
            assertNull(reloaded.get(ns, utf8("empty_val")))

            // Clear only removes keys in target namespace.
            assertEquals(3, reloaded.clear(ns))
            assertTrue(reloaded.listKeys(ns).isEmpty())
            assertArrayEquals(utf8("light-sand"), reloaded.get("other_ns", utf8("theme_pref")))
        } finally {
            host.clearAllPreferences()
        }
    }

    @Test
    fun validationRejectsInvalidNamespacesKeysValuesAndBadBatchesAtomically() {
        val context = RuntimeEnvironment.getApplication()
        val host = AndroidStorageHost(context, prefsName = "nv_storage_val_${UUID.randomUUID()}")
        try {
            val badNamespaces = listOf("", ".", "..", "a..b", "bad.", "bad/ns", "CON", "lpt9", "a".repeat(129))
            for (bad in badNamespaces) {
                try {
                    host.put(bad, utf8("k"), utf8("v"))
                    fail("expected INVALID_ARG for namespace '$bad'")
                } catch (e: WireCodec.DirectException) {
                    assertEquals("namespace='$bad'", WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
                }
            }

            try {
                host.put("valid_ns", ByteArray(0), utf8("v"))
                fail("expected INVALID_ARG for empty key")
            } catch (e: WireCodec.DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }

            try {
                host.put("valid_ns", ByteArray(StorageCodec.MAX_KEY_LEN + 1) { 0x41 }, utf8("v"))
                fail("expected INVALID_ARG for oversized key")
            } catch (e: WireCodec.DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }

            try {
                host.commitBatch(
                    "valid_ns",
                    listOf(
                        StorageWriteOp.Put(utf8("should_not_commit"), utf8("v")),
                        StorageWriteOp.Put(ByteArray(0), utf8("bad")),
                    ),
                )
                fail("expected INVALID_ARG for mid-batch empty key")
            } catch (e: WireCodec.DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }
            assertNull(host.get("valid_ns", utf8("should_not_commit")))
        } finally {
            host.clearAllPreferences()
        }
    }

    @Test
    fun rejectsMalformedBase64NonStringEnvelopesAndInvalidPrefsNames() {
        val context = RuntimeEnvironment.getApplication()

        // Invalid SharedPreferences names throw DirectException(INVALID_ARG), not IllegalArgumentException.
        for (badPrefs in listOf("", ".", "..", "../escape", "dir/file", "dir\\file", "a..b", "bad\u0000name")) {
            try {
                AndroidStorageHost(context, prefsName = badPrefs)
                fail("expected INVALID_ARG for prefsName '$badPrefs'")
            } catch (e: WireCodec.DirectException) {
                assertEquals("prefsName='$badPrefs'", WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }
        }

        // Strict RFC 4648 base64 validation rejects whitespace, unpadded, bad padding, and base64url.
        assertArrayEquals(ByteArray(0), StorageCodec.decodeValue("v1:"))
        assertArrayEquals(byteArrayOf(0x41), StorageCodec.decodeValue("v1:QQ=="))
        assertArrayEquals(byteArrayOf(0x41, 0x42), StorageCodec.decodeValue("v1:QUI="))
        assertArrayEquals(byteArrayOf(0x41, 0x42, 0x43), StorageCodec.decodeValue("v1:QUJD"))

        val badEnvelopes = listOf(
            "QQ==",          // missing v1: prefix
            "v2:QQ==",       // wrong version prefix
            "v1:QQ",         // unpadded (len % 4 != 0)
            "v1:QUI",        // unpadded (len % 4 != 0)
            "v1:QQ==\n",     // trailing newline
            "v1: QQ==",      // leading space
            "v1:Q Q==",      // embedded whitespace
            "v1:====",       // 4 pad chars
            "v1:A===",       // 3 pad chars
            "v1:QQ=A",       // pad not at end
            "v1:QQ==QQ==",   // mid-string pad
            "v1:QQ-_",       // base64url chars
            "v1:QQ@!",       // illegal chars
            "v1:QR==",       // non-zero trailing pad bits (padCount=2, sextet 17 & 0x0F != 0)
            "v1:QUJ=",       // non-zero trailing pad bits (padCount=1, sextet 9 & 0x03 != 0)
        )
        for (bad in badEnvelopes) {
            try {
                StorageCodec.decodeValue(bad)
                fail("expected CODEC error for malformed envelope '$bad'")
            } catch (e: WireCodec.DirectException) {
                assertEquals("envelope='$bad'", WireCodec.ModStatus.CODEC.code, e.statusCode())
            }
        }

        // Non-String entry in SharedPreferences throws DirectException(CODEC) via O(1) getString().
        val prefsName = "nv_storage_cast_${UUID.randomUUID()}"
        val host = AndroidStorageHost(context, prefsName = prefsName)
        try {
            val encodedKey = StorageCodec.encodeKey("cast_ns", utf8("int_entry"))
            context.getSharedPreferences(prefsName, Context.MODE_PRIVATE)
                .edit()
                .putInt(encodedKey, 42)
                .commit()
            try {
                host.get("cast_ns", utf8("int_entry"))
                fail("expected CODEC error for non-String SharedPreferences entry")
            } catch (e: WireCodec.DirectException) {
                assertEquals(WireCodec.ModStatus.CODEC.code, e.statusCode())
            }
        } finally {
            host.clearAllPreferences()
        }
    }
}
