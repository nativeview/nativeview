package io.github.nativeview.securestore

import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HybridSecureStoreHost
import java.io.File
import java.io.FileOutputStream
import java.nio.charset.StandardCharsets
import java.nio.file.AtomicMoveNotSupportedException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Provides the AES-256-GCM master [SecretKey] for [AndroidSecureStoreHost].
 *
 * Production uses [AndroidKeyStoreProvider] (hardware-backed `AndroidKeyStore`, zero deprecated
 * `androidx.security:security-crypto`). Tests under Robolectric may inject an explicit test key
 * provider to exercise full AES-256-GCM encryption/AAD/tamper/atomic-file semantics when the host
 * JVM lacks `AndroidKeyStore`.
 */
interface SecureStoreKeyProvider {
    fun getOrCreateAesKey(): SecretKey
}

/**
 * Default production key provider backed directly by `java.security.KeyStore("AndroidKeyStore")`.
 * Throws [WireCodec.DirectException] with [WireCodec.ModStatus.UNSUPPORTED] if `AndroidKeyStore`
 * is genuinely unavailable rather than falling back to plaintext.
 */
class AndroidKeyStoreProvider(
    private val keyAlias: String = DEFAULT_KEY_ALIAS,
) : SecureStoreKeyProvider {
    @Volatile private var cachedKey: SecretKey? = null

    override fun getOrCreateAesKey(): SecretKey {
        cachedKey?.let { return it }
        synchronized(this) {
            cachedKey?.let { return it }
            val keyStore = try {
                KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
            } catch (e: Throwable) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.UNSUPPORTED.code,
                    "AndroidKeyStore unavailable: ${e.message}",
                )
            }
            val existing = try {
                keyStore.getKey(keyAlias, null) as? SecretKey
            } catch (e: Throwable) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "AndroidKeyStore key read failed: ${e.message}",
                )
            }
            if (existing != null) {
                cachedKey = existing
                return existing
            }

            val created = try {
                val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
                val spec = KeyGenParameterSpec.Builder(
                    keyAlias,
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                )
                    .setKeySize(256)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setRandomizedEncryptionRequired(true)
                    .build()
                generator.init(spec)
                generator.generateKey()
            } catch (e: Throwable) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.UNSUPPORTED.code,
                    "AndroidKeyStore key generation failed: ${e.message}",
                )
            }
            cachedKey = created
            return created
        }
    }

    companion object {
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val DEFAULT_KEY_ALIAS = "io.github.nativeview.secure_store.aes256gcm.v1"
    }
}

/**
 * Native Android Direct-FFI secure-store leaf using `AndroidKeyStore` AES-256-GCM + atomic private
 * binary ciphertext files in `noBackupFilesDir` with per-`(service, account)` GCM AAD binding.
 */
class AndroidSecureStoreHost(
    context: Context,
    private val keyProvider: SecureStoreKeyProvider = AndroidKeyStoreProvider(),
    private val storeDir: File = File((context.applicationContext ?: context).noBackupFilesDir, "nativeview_secure_store"),
) : HybridSecureStoreHost {
    private val lock = Any()

    override fun get(surfaceToken: Long, service: String, account: String): ByteArray? {
        validateKey(service, account)
        val file = entryFile(service, account)
        val blob = synchronized(lock) {
            if (!file.isFile) return null
            try {
                file.readBytes()
            } catch (e: Throwable) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "secure-store read failed: ${e.message}",
                )
            }
        }
        return decryptEnvelope(blob, service, account)
    }

    override fun set(surfaceToken: Long, service: String, account: String, secret: ByteArray) {
        validateKey(service, account)
        val envelope = encryptEnvelope(secret, service, account)
        val target = entryFile(service, account)
        synchronized(lock) {
            if (!storeDir.exists() && !storeDir.mkdirs() && !storeDir.exists()) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "failed to create secure-store directory",
                )
            }
            val tmp = File(storeDir, "${target.name}.tmp.${System.nanoTime()}")
            try {
                FileOutputStream(tmp).use { fos ->
                    fos.write(envelope)
                    fos.fd.sync()
                }
                // Replace atomically WITHOUT unlinking `target` first so a crash or failed rename
                // never loses the previously committed secret.
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    try {
                        Files.move(
                            tmp.toPath(),
                            target.toPath(),
                            StandardCopyOption.REPLACE_EXISTING,
                            StandardCopyOption.ATOMIC_MOVE,
                        )
                    } catch (_: AtomicMoveNotSupportedException) {
                        Files.move(tmp.toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING)
                    }
                } else if (!tmp.renameTo(target)) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.IO_ERROR.code,
                        "atomic secure-store commit failed",
                    )
                }
            } catch (e: WireCodec.DirectException) {
                tmp.delete()
                throw e
            } catch (e: Throwable) {
                tmp.delete()
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "secure-store write failed: ${e.message}",
                )
            }
        }
    }

    override fun delete(surfaceToken: Long, service: String, account: String): Boolean {
        validateKey(service, account)
        val target = entryFile(service, account)
        return synchronized(lock) {
            if (!target.exists()) false else target.delete()
        }
    }

    private fun validateKey(service: String, account: String) {
        if (service.isEmpty() || account.isEmpty()) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "secure-store service and account must be non-empty",
            )
        }
        if (service.indexOf('\u0000') >= 0 || account.indexOf('\u0000') >= 0) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "secure-store key must not contain NUL bytes",
            )
        }
    }

    private fun entryFile(service: String, account: String): File {
        val digest = MessageDigest.getInstance("SHA-256")
        val canonical = "${service.length}:$service:${account.length}:$account"
        val hash = digest.digest(canonical.toByteArray(StandardCharsets.UTF_8))
        val hex = StringBuilder(hash.size * 2)
        for (b in hash) {
            hex.append(HEX_CHARS[(b.toInt() ushr 4) and 0x0F])
            hex.append(HEX_CHARS[b.toInt() and 0x0F])
        }
        return File(storeDir, "$hex.bin")
    }

    internal fun aadFor(service: String, account: String): ByteArray {
        val svcBytes = service.toByteArray(StandardCharsets.UTF_8)
        val accBytes = account.toByteArray(StandardCharsets.UTF_8)
        val prefix = "NVSSv1:${svcBytes.size}:${accBytes.size}:".toByteArray(StandardCharsets.UTF_8)
        val out = ByteArray(prefix.size + svcBytes.size + accBytes.size)
        prefix.copyInto(out, destinationOffset = 0)
        svcBytes.copyInto(out, destinationOffset = prefix.size)
        accBytes.copyInto(out, destinationOffset = prefix.size + svcBytes.size)
        return out
    }

    private fun encryptEnvelope(plaintext: ByteArray, service: String, account: String): ByteArray {
        val key = keyProvider.getOrCreateAesKey()
        return try {
            val cipher = Cipher.getInstance(CIPHER_TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, key)
            cipher.updateAAD(aadFor(service, account))
            val ciphertext = cipher.doFinal(plaintext)
            val iv = cipher.iv
            if (iv == null || iv.isEmpty() || iv.size > 255) {
                throw WireCodec.DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, "invalid GCM IV")
            }
            val out = ByteArray(HEADER_BYTES + iv.size + ciphertext.size)
            MAGIC.copyInto(out, destinationOffset = 0)
            out[4] = VERSION
            out[5] = iv.size.toByte()
            iv.copyInto(out, destinationOffset = HEADER_BYTES)
            ciphertext.copyInto(out, destinationOffset = HEADER_BYTES + iv.size)
            out
        } catch (e: WireCodec.DirectException) {
            throw e
        } catch (e: GeneralSecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "secure-store encryption failed: ${e.message}",
            )
        }
    }

    private fun decryptEnvelope(blob: ByteArray, service: String, account: String): ByteArray {
        if (blob.size < HEADER_BYTES + 12 + 16 ||
            blob[0] != MAGIC[0] || blob[1] != MAGIC[1] ||
            blob[2] != MAGIC[2] || blob[3] != MAGIC[3] ||
            blob[4] != VERSION
        ) {
            throw WireCodec.DirectException(WireCodec.ModStatus.IO_ERROR.code, "corrupted secure-store header")
        }
        val ivLen = blob[5].toInt() and 0xFF
        if (ivLen < 12 || HEADER_BYTES + ivLen + 16 > blob.size) {
            throw WireCodec.DirectException(WireCodec.ModStatus.IO_ERROR.code, "corrupted secure-store IV")
        }
        val key = keyProvider.getOrCreateAesKey()
        return try {
            val iv = blob.copyOfRange(HEADER_BYTES, HEADER_BYTES + ivLen)
            val cipher = Cipher.getInstance(CIPHER_TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(GCM_TAG_BITS, iv))
            cipher.updateAAD(aadFor(service, account))
            cipher.doFinal(blob, HEADER_BYTES + ivLen, blob.size - (HEADER_BYTES + ivLen))
        } catch (e: WireCodec.DirectException) {
            throw e
        } catch (e: GeneralSecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "secure-store authentication/decryption failed: ${e.message}",
            )
        }
    }

    companion object {
        private const val CIPHER_TRANSFORMATION = "AES/GCM/NoPadding"
        private const val GCM_TAG_BITS = 128
        private const val HEADER_BYTES = 6
        private const val VERSION: Byte = 1
        private val MAGIC = byteArrayOf('N'.code.toByte(), 'V'.code.toByte(), 'S'.code.toByte(), 'S'.code.toByte())
        private val HEX_CHARS = "0123456789abcdef".toCharArray()
    }
}
