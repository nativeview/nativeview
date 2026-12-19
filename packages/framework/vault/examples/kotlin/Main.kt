package io.github.nativeview.vault.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.KdfParams
import io.github.nativeview.hybrid.KdfPreset
import io.github.nativeview.hybrid.VaultClient
import io.github.nativeview.hybrid.VaultDirectConstants
import kotlinx.coroutines.runBlocking

/**
 * Minimal wire [NvTransport] so this example compiles and runs standalone on desktop JVM.
 * In a NativeView app, load `VaultModule` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalVaultTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            VaultDirectConstants.METHOD_GENERATE_KEY -> {
                w.putU64(1L)
                w.toByteArray()
            }
            VaultDirectConstants.METHOD_DESTROY_KEY -> ByteArray(0)
            VaultDirectConstants.METHOD_EXPORT_RECOVERY_KEY -> "NVVK-DEMO-DEMO".toByteArray()
            VaultDirectConstants.METHOD_SEAL_WITH_KEY -> {
                val r = WireCodec.Reader(request)
                r.readU64()
                r.readStr()
                r.readBytes()
                val plaintext = r.readBytes()
                r.requireEnd()
                byteArrayOf('N'.code.toByte(), 'V'.code.toByte(), 'V'.code.toByte(), 'T'.code.toByte()) + plaintext
            }
            VaultDirectConstants.METHOD_OPEN_WITH_KEY -> {
                val r = WireCodec.Reader(request)
                r.readU64()
                r.readStr()
                r.readBytes()
                val envelope = r.readBytes()
                r.requireEnd()
                envelope.copyOfRange(4, envelope.size)
            }
            VaultDirectConstants.METHOD_KDF_PARAMS -> {
                KdfParams(256, 1, 1).encodeWire(w)
                w.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        when (methodId) {
            VaultDirectConstants.METHOD_SEAL_PORTABLE -> {
                val r = WireCodec.Reader(request)
                r.readStr()
                r.readU32()
                r.readBytes()
                val plaintext = r.readBytes()
                r.requireEnd()
                onComplete.onComplete(0, byteArrayOf('N'.code.toByte(), 'V'.code.toByte(), 'V'.code.toByte(), 'B'.code.toByte()) + plaintext)
            }
            VaultDirectConstants.METHOD_OPEN_PORTABLE -> {
                val r = WireCodec.Reader(request)
                r.readStr()
                r.readBytes()
                val bundle = r.readBytes()
                r.requireEnd()
                onComplete.onComplete(0, bundle.copyOfRange(4, bundle.size))
            }
            else -> onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
        }
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

fun main() = runBlocking {
    NvServiceRegistry.setDefaultTransport(LocalVaultTransport())
    // #region quickstart
    VaultClient().use { vault ->
        val aad = "note:1".toByteArray()
        val secret = "encrypted note body".toByteArray()

        vault.generateKey().use { key ->
            val envelope = vault.sealWithKey(key, "notes", aad, secret)
            val opened = vault.openWithKey(key, "notes", aad, envelope)
            check(opened.contentEquals(secret))

            val recovery = vault.exportRecoveryKey(key)
            check(recovery.startsWith("NVVK-"))
        }

        val bundle = vault.sealPortable(
            "correct horse battery staple",
            KdfPreset.FastForTests,
            aad,
            secret,
        )
        val unwrapped = vault.openPortable("correct horse battery staple", aad, bundle)
        check(unwrapped.contentEquals(secret))
        // #endregion quickstart
        println("Kotlin VaultClient example passed")
    }
}
