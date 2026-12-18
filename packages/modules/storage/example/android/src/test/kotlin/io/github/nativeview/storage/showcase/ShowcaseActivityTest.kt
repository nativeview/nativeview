package io.github.nativeview.storage.showcase

import android.content.Intent
import android.view.View
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.StorageDirectConstants
import io.github.nativeview.storage.AndroidStorageHost
import io.github.nativeview.storage.StorageCodec
import io.github.nativeview.storage.StorageWriteOp
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import java.nio.charset.StandardCharsets
import java.util.UUID

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private fun launchIsolated(): Pair<ActivityController<ShowcaseActivity>, String> {
        val prefsName = "nv_storage_showcase_test_${UUID.randomUUID()}"
        val intent = Intent(RuntimeEnvironment.getApplication(), ShowcaseActivity::class.java)
            .putExtra(ShowcaseActivity.EXTRA_PREFS_NAME, prefsName)
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java, intent).setup()
        return controller to prefsName
    }

    private fun click(activity: ShowcaseActivity, tag: String) {
        val view = activity.window.decorView.findViewWithTag<View>(tag)
        assertNotNull("expected view with tag '$tag'", view)
        view.performClick()
    }

    @Test
    fun crudOverwriteDeleteAndClearOverRealSharedPreferences() {
        val (controller, _) = launchIsolated()
        val activity = controller.get()
        try {
            assertEquals(0, activity.model.keyCount)

            // Missing key read.
            activity.keyInput.setText("missing_key")
            click(activity, ShowcaseActivity.TAG_BTN_GET)
            assertNull(activity.model.lastReadBytes)
            assertTrue(activity.readbackView.text.toString().contains("<not found>"))

            // Put + Get UTF-8.
            activity.keyInput.setText("session_key")
            activity.valueInput.setText("value-v1")
            click(activity, ShowcaseActivity.TAG_BTN_PUT)
            assertEquals(1, activity.model.keyCount)
            assertNull(activity.model.lastError)

            click(activity, ShowcaseActivity.TAG_BTN_GET)
            assertArrayEquals("value-v1".toByteArray(StandardCharsets.UTF_8), activity.model.lastReadBytes)

            // Overwrite keeps count at 1.
            activity.valueInput.setText("value-v2")
            click(activity, ShowcaseActivity.TAG_BTN_PUT)
            assertEquals(1, activity.model.keyCount)
            click(activity, ShowcaseActivity.TAG_BTN_GET)
            assertArrayEquals("value-v2".toByteArray(StandardCharsets.UTF_8), activity.model.lastReadBytes)

            // Delete existing & double-delete absent.
            click(activity, ShowcaseActivity.TAG_BTN_DELETE)
            assertEquals(0, activity.model.keyCount)
            assertNull(activity.model.lastReadBytes)
            assertNull(activity.model.lastError)

            click(activity, ShowcaseActivity.TAG_BTN_DELETE)
            assertTrue(activity.model.lastOp.contains("Delete Absent"))
            assertNull(activity.model.lastError)

            // Batch seed + clear namespace.
            click(activity, ShowcaseActivity.TAG_BTN_BATCH_SEED)
            assertEquals(3, activity.model.keyCount)
            assertEquals(1u, activity.model.counterValue)
            click(activity, ShowcaseActivity.TAG_BTN_CLEAR_NS)
            assertEquals(0, activity.model.keyCount)
        } finally {
            activity.model.clearAllForTeardown()
            controller.destroy()
        }
    }

    @Test
    fun presetsPrefixEnumerationAndNamespaceIsolation() {
        val (controller, _) = launchIsolated()
        val activity = controller.get()
        try {
            click(activity, ShowcaseActivity.TAG_BTN_SAVE_THEME)
            assertEquals("dark-ocean", activity.model.themePref)
            click(activity, ShowcaseActivity.TAG_BTN_SAVE_THEME)
            assertEquals("light-sand", activity.model.themePref)

            click(activity, ShowcaseActivity.TAG_BTN_SAVE_DRAFT)
            click(activity, ShowcaseActivity.TAG_BTN_SAVE_DRAFT)
            assertEquals("Offline draft #2 — café 🚀", activity.model.draftNote)

            click(activity, ShowcaseActivity.TAG_BTN_INC_COUNTER)
            click(activity, ShowcaseActivity.TAG_BTN_INC_COUNTER)
            assertEquals(2u, activity.model.counterValue)
            assertArrayEquals(byteArrayOf(0x02, 0x00, 0x00, 0x00), activity.model.counterRaw)

            // Prefix filter returns matching keys only.
            activity.prefixInput.setText("draft_")
            click(activity, ShowcaseActivity.TAG_BTN_APPLY_PREFIX)
            assertEquals(listOf("draft_note"), activity.model.entries.map { it.keyText })

            click(activity, ShowcaseActivity.TAG_BTN_RESET_PREFIX)
            assertEquals(
                listOf("counter_bytes", "draft_note", "theme_pref"),
                activity.model.entries.map { it.keyText },
            )

            // Namespace isolation.
            click(activity, ShowcaseActivity.TAG_BTN_NS_SECONDARY)
            assertEquals(ShowcasePresets.SECONDARY_NAMESPACE, activity.model.namespace)
            assertEquals(0, activity.model.keyCount)

            activity.keyInput.setText("isolated_key")
            activity.valueInput.setText("isolated_val")
            click(activity, ShowcaseActivity.TAG_BTN_PUT)
            assertEquals(1, activity.model.keyCount)

            click(activity, ShowcaseActivity.TAG_BTN_NS_DEFAULT)
            assertEquals(3, activity.model.keyCount)
            click(activity, ShowcaseActivity.TAG_BTN_CLEAR_NS)
            assertEquals(0, activity.model.keyCount)

            click(activity, ShowcaseActivity.TAG_BTN_NS_SECONDARY)
            assertEquals(1, activity.model.keyCount)
            activity.keyInput.setText("isolated_key")
            click(activity, ShowcaseActivity.TAG_BTN_GET)
            assertArrayEquals("isolated_val".toByteArray(StandardCharsets.UTF_8), activity.model.lastReadBytes)
        } finally {
            activity.model.clearAllForTeardown()
            controller.destroy()
        }
    }

    @Test
    fun unicodeEmptyBinaryAndOversizeEdgeCases() {
        val (controller, _) = launchIsolated()
        val activity = controller.get()
        try {
            // Unicode key & value.
            activity.keyInput.setText("clé_日本語_🔑")
            activity.valueInput.setText("héllo 世界 🚀")
            click(activity, ShowcaseActivity.TAG_BTN_PUT)
            assertNull(activity.model.lastError)
            click(activity, ShowcaseActivity.TAG_BTN_GET)
            assertArrayEquals("héllo 世界 🚀".toByteArray(StandardCharsets.UTF_8), activity.model.lastReadBytes)

            // Empty payload distinct from absent null.
            activity.keyInput.setText("empty_val")
            activity.valueInput.setText("")
            click(activity, ShowcaseActivity.TAG_BTN_PUT)
            assertNull(activity.model.lastError)
            click(activity, ShowcaseActivity.TAG_BTN_GET)
            assertArrayEquals(ByteArray(0), activity.model.lastReadBytes)
            assertEquals("(empty, 0 B)", activity.model.formattedLastRead())

            // Binary payload with embedded 0x00 and high bytes.
            activity.keyInput.setText("bin_blob")
            click(activity, ShowcaseActivity.TAG_BTN_PUT_BINARY)
            assertNull(activity.model.lastError)
            click(activity, ShowcaseActivity.TAG_BTN_GET)
            assertArrayEquals(ShowcasePresets.BINARY_SAMPLE, activity.model.lastReadBytes)
            assertTrue(activity.model.formattedLastRead().startsWith("hex: 00 01 7F 80 FE FF 2A"))

            // Oversize value (>16 MiB) fails with INVALID_ARG without mutating store.
            val oversized = ByteArray(StorageCodec.MAX_VALUE_LEN + 1)
            assertFalse(
                activity.model.putRaw(
                    "oversize_val".toByteArray(StandardCharsets.UTF_8),
                    oversized,
                    "Oversize Value",
                ),
            )
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity.model.lastErrorStatus)
            assertNull(activity.model.getValue("oversize_val"))
        } finally {
            activity.model.clearAllForTeardown()
            controller.destroy()
        }
    }

    @Test
    fun persistenceAcrossHostReopenActivityRecreationAndCleanTeardown() {
        val (controller, prefsName) = launchIsolated()
        var current = controller.get()
        try {
            click(current, ShowcaseActivity.TAG_BTN_BATCH_SEED)
            click(current, ShowcaseActivity.TAG_BTN_SAVE_DRAFT)
            click(current, ShowcaseActivity.TAG_BTN_INC_COUNTER)
            assertEquals(2u, current.model.counterValue)

            // 1. Reopen host inside the running Activity.
            click(current, ShowcaseActivity.TAG_BTN_REOPEN)
            assertEquals(3, current.model.keyCount)
            assertEquals(2u, current.model.counterValue)
            assertEquals("Offline draft #2 — café 🚀", current.model.draftNote)

            // 2. Recreate Activity completely and verify persisted SharedPreferences state reloads.
            current = controller.recreate().get()
            assertEquals(3, current.model.keyCount)
            assertEquals("dark-ocean", current.model.themePref)
            assertEquals("Offline draft #2 — café 🚀", current.model.draftNote)
            assertEquals(2u, current.model.counterValue)

            // 3. Direct AndroidStorageHost against same prefsName sees identical data.
            val independentHost = AndroidStorageHost(RuntimeEnvironment.getApplication(), prefsName = prefsName)
            assertArrayEquals(
                "Offline draft #2 — café 🚀".toByteArray(StandardCharsets.UTF_8),
                independentHost.get(
                    ShowcasePresets.DEFAULT_NAMESPACE,
                    ShowcasePresets.KEY_DRAFT_NOTE.toByteArray(StandardCharsets.UTF_8),
                ),
            )
        } finally {
            current.model.clearAllForTeardown()
            controller.destroy()
            // Non-config destroy clears value input cleanly.
            assertEquals("", current.valueInput.text.toString())
        }
    }

    @Test
    fun validationProbesBoundedLogAndGeneratedConstantsSanity() {
        val (controller, _) = launchIsolated()
        val activity = controller.get()
        try {
            for (probe in ValidationProbe.entries) {
                click(activity, "btn_probe_${probe.name.lowercase()}")
                assertEquals(
                    "probe ${probe.label} must assert ModStatus.INVALID_ARG",
                    WireCodec.ModStatus.INVALID_ARG,
                    activity.model.lastProbeStatus,
                )
                assertNull("passing probe must clear lastError", activity.model.lastError)
            }

            repeat(ShowcaseModel.MAX_LOG_ENTRIES + 12) { idx ->
                activity.model.getValue("missing_$idx")
            }
            assertEquals(ShowcaseModel.MAX_LOG_ENTRIES, activity.model.logs.size)

            click(activity, ShowcaseActivity.TAG_BTN_CLEAR_LOG)
            assertTrue(activity.model.logs.isEmpty())
            assertEquals("(log empty)", activity.logView.text.toString())

            assertTrue(StorageDirectConstants.SERVICE_ID >= 0x10000000)
            assertEquals(1, StorageDirectConstants.METHOD_GET)
            assertEquals(2, StorageDirectConstants.METHOD_PUT)
            assertEquals(3, StorageDirectConstants.METHOD_DELETE)
        } finally {
            activity.model.clearAllForTeardown()
            controller.destroy()
        }
    }

    @Test
    fun maliciousIntentPrefsNameFallsBackSafelyAndDirectGetHandlesHighUIntCounters() {
        // Malicious external Intent EXTRA_PREFS_NAME values never crash the exported Activity.
        for (badPrefs in listOf("", ".", "..", "../escape", "dir/sub", "dir\\sub", "null\u0000byte")) {
            val intent = Intent(RuntimeEnvironment.getApplication(), ShowcaseActivity::class.java)
                .putExtra(ShowcaseActivity.EXTRA_PREFS_NAME, badPrefs)
            val ctrl = Robolectric.buildActivity(ShowcaseActivity::class.java, intent).setup()
            try {
                assertEquals(
                    "bad prefsName '$badPrefs' must fall back to DEFAULT_PREFS_NAME",
                    ShowcaseModel.DEFAULT_PREFS_NAME,
                    ctrl.get().model.prefsName,
                )
            } finally {
                ctrl.destroy()
            }
        }

        // Direct get() reads presets even when >256 lexicographically earlier keys exist,
        // and counter_bytes formats unsigned UInt by key name (not heuristic zero-byte scan).
        val (controller, _) = launchIsolated()
        val activity = controller.get()
        try {
            val highCounter: UInt = 0x80010203u // > Int.MAX_VALUE and zero-byte free
            val ops = ArrayList<StorageWriteOp>(263)
            for (idx in 0 until 260) {
                val key = String.format("000_pad_%03d", idx).toByteArray(StandardCharsets.UTF_8)
                ops.add(StorageWriteOp.Put(key, "pad".toByteArray(StandardCharsets.UTF_8)))
            }
            ops.add(
                StorageWriteOp.Put(
                    ShowcasePresets.KEY_THEME_PREF.toByteArray(StandardCharsets.UTF_8),
                    "high-contrast".toByteArray(StandardCharsets.UTF_8),
                ),
            )
            ops.add(
                StorageWriteOp.Put(
                    ShowcasePresets.KEY_DRAFT_NOTE.toByteArray(StandardCharsets.UTF_8),
                    "deep-note".toByteArray(StandardCharsets.UTF_8),
                ),
            )
            ops.add(
                StorageWriteOp.Put(
                    ShowcasePresets.KEY_COUNTER_BYTES.toByteArray(StandardCharsets.UTF_8),
                    ShowcasePresets.encodeCounterBytes(highCounter),
                ),
            )
            activity.model.host.commitBatch(activity.model.namespace, ops)
            activity.model.reload("Reload >256 keys")

            assertEquals(ShowcaseModel.DEFAULT_SCAN_LIMIT, activity.model.entries.size)
            assertEquals("high-contrast", activity.model.themePref)
            assertEquals("deep-note", activity.model.draftNote)
            assertEquals(highCounter, activity.model.counterValue)

            // Unsigned UInt formatting by key name vs hex fallback for arbitrary 4-byte binary keys.
            assertEquals(
                "$highCounter [03 02 01 80]",
                ShowcasePresets.formatDisplayValue(
                    ShowcasePresets.encodeCounterBytes(highCounter),
                    key = ShowcasePresets.KEY_COUNTER_BYTES,
                ),
            )
            assertEquals(
                "hex: 00 01 02 03",
                ShowcasePresets.formatDisplayValue(byteArrayOf(0x00, 0x01, 0x02, 0x03), key = "raw_blob"),
            )
            assertArrayEquals(
                ShowcasePresets.encodeCounterBytes(highCounter),
                activity.model.getValue(ShowcasePresets.KEY_COUNTER_BYTES),
            )
            assertEquals("$highCounter [03 02 01 80]", activity.model.formattedLastRead())
        } finally {
            activity.model.clearAllForTeardown()
            controller.destroy()
        }
    }

    @Test
    fun switchNamespaceValidatesBeforeMutatingState() {
        val (controller, _) = launchIsolated()
        val activity = controller.get()
        try {
            val initialNs = activity.model.namespace
            assertEquals(ShowcasePresets.DEFAULT_NAMESPACE, initialNs)
            click(activity, ShowcaseActivity.TAG_BTN_SAVE_THEME)
            assertEquals(1, activity.model.keyCount)

            for (badNs in listOf("", ".", "..", "bad..ns", "bad/ns", "CON")) {
                assertFalse("invalid namespace '$badNs' must be rejected", activity.model.switchNamespace(badNs))
                assertEquals(initialNs, activity.model.namespace)
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity.model.lastErrorStatus)
                assertEquals(1, activity.model.keyCount)
            }

            // Valid namespace still switches cleanly and clears error.
            assertTrue(activity.model.switchNamespace(ShowcasePresets.SECONDARY_NAMESPACE))
            assertEquals(ShowcasePresets.SECONDARY_NAMESPACE, activity.model.namespace)
            assertNull(activity.model.lastError)
        } finally {
            activity.model.clearAllForTeardown()
            controller.destroy()
        }
    }
}
