package io.github.nativeview.storage.showcase

import android.content.Context
import android.system.Os
import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.hybrid.StorageClient
import io.github.nativeview.storage.StorageModule
import java.io.File

/**
 * Runs a live end-to-end persistence check against the dynamically linked `libnv_runtime.so` +
 * `libnv_android_shell.so` + auto-registered `libnativeview_storage.so` Rust WAL when native
 * libraries are packaged in the APK (`jniLibs/<abi>/`).
 *
 * Returns a short human-readable status line, or `null` when native libraries are not packaged
 * (e.g. JVM Robolectric unit tests).
 */
internal object NativeRustWalCheck {
    private val key = "android_dyn_wal_key".toByteArray(Charsets.UTF_8)
    private val payload = byteArrayOf(0x00, 0xCA.toByte(), 0xFE.toByte(), 0xBA.toByte(), 0xBE.toByte(), 0x42)

    fun run(context: Context): String? {
        val walDir = File(context.filesDir, "nv-rust-wal-verify").apply { mkdirs() }
        try {
            Os.setenv("NV_STORAGE_DATA_DIR", walDir.absolutePath, true)
            StorageModule.load()
        } catch (_: UnsatisfiedLinkError) {
            return null
        } catch (_: Throwable) {
            return null
        }

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        if (handle == 0L) {
            return "Rust WAL (libnv_runtime + libnativeview_storage): FAIL (NativeRuntime.create=0)"
        }
        return try {
            JniNvTransport(handle).use { tx ->
                StorageClient(tx).use { client ->
                    val preexisting = client.get("android_dyn_ns", key)
                    val persistedFromPrevRun = preexisting != null && preexisting.contentEquals(payload)
                    client.put("android_dyn_ns", key, payload)
                    val readBack = client.get("android_dyn_ns", key)
                    val match = readBack != null && readBack.contentEquals(payload)
                    if (!match) {
                        "Rust WAL (libnv_runtime + libnativeview_storage): FAIL (readback mismatch)"
                    } else {
                        val relaunchTag = if (persistedFromPrevRun) "relaunch-persisted=YES" else "initial-write=OK"
                        "Rust WAL (libnv_runtime.so + libnativeview_storage.so): PASS (6 B $relaunchTag)"
                    }
                }
            }
        } catch (t: Throwable) {
            "Rust WAL (libnv_runtime + libnativeview_storage): FAIL (${t.javaClass.simpleName}: ${t.message})"
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
