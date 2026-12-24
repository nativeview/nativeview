package io.github.nativeview.storage

import android.content.Context
import android.content.SharedPreferences
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.HybridStorageSpec

/** Single mutation inside an atomic [StorageStore.commitBatch] transaction. */
sealed class StorageWriteOp {
    class Put(val key: ByteArray, val value: ByteArray) : StorageWriteOp()
    class Delete(val key: ByteArray) : StorageWriteOp()
}

/** Key/value pair returned by [StorageStore.scanPrefix] in lexicographical byte order. */
class StorageEntry(
    val key: ByteArray,
    val value: ByteArray,
)

/** Full namespaced binary KV storage interface shared by Android storage hosts. */
interface StorageStore : HybridStorageSpec {
    fun scanPrefix(namespace: String, prefix: ByteArray, limit: Int): List<StorageEntry>
    fun scanPrefix(namespace: String, prefix: String, limit: Int): List<StorageEntry> =
        scanPrefix(namespace, WireCodec.rawBytes(prefix), limit)
    fun listKeys(namespace: String): List<ByteArray> =
        scanPrefix(namespace, ByteArray(0), StorageCodec.MAX_BATCH_OPS).map { it.key }
    fun commitBatch(namespace: String, ops: List<StorageWriteOp>)
    fun clear(namespace: String): Int
}

/**
 * Native Android storage host backed directly by `android.content.SharedPreferences` with
 * deterministic hex key scoping (`nv:kv:v1:<namespace>:<hex(key)>`), versioned base64 binary
 * payloads (`v1:<base64>`), synchronous `commit()` durability, and strict validation matching
 * `nativeview-storage`.
 */
class AndroidStorageHost(
    context: Context,
    val prefsName: String = DEFAULT_PREFS_NAME,
    val keyPrefix: String = StorageCodec.DEFAULT_KEY_PREFIX,
) : StorageStore {
    init {
        StorageCodec.validatePrefsName(prefsName)
    }

    private val appContext: Context = context.applicationContext ?: context
    private val prefs: SharedPreferences = appContext.getSharedPreferences(prefsName, Context.MODE_PRIVATE)
    private val lock = Any()

    override fun get(namespace: String, key: ByteArray): ByteArray? {
        val encodedKey = StorageCodec.encodeKey(namespace, key, keyPrefix)
        val str = synchronized(lock) {
            try {
                prefs.getString(encodedKey, null)
            } catch (_: ClassCastException) {
                throw DirectException(
                    WireCodec.ModStatus.CODEC.code,
                    "storage entry is not a String envelope",
                )
            }
        } ?: return null
        return StorageCodec.decodeValue(str)
    }

    override fun put(namespace: String, key: ByteArray, value: ByteArray) {
        val encodedKey = StorageCodec.encodeKey(namespace, key, keyPrefix)
        val encodedValue = StorageCodec.encodeValue(value)
        synchronized(lock) {
            val committed = prefs.edit().putString(encodedKey, encodedValue).commit()
            if (!committed) {
                throw DirectException(WireCodec.ModStatus.IO_ERROR.code, "SharedPreferences commit failed")
            }
        }
    }

    override fun delete(namespace: String, key: ByteArray): Boolean {
        val encodedKey = StorageCodec.encodeKey(namespace, key, keyPrefix)
        synchronized(lock) {
            if (!prefs.contains(encodedKey)) return false
            val committed = prefs.edit().remove(encodedKey).commit()
            if (!committed) {
                throw DirectException(WireCodec.ModStatus.IO_ERROR.code, "SharedPreferences delete commit failed")
            }
            return true
        }
    }

    override fun scanPrefix(namespace: String, prefix: ByteArray, limit: Int): List<StorageEntry> {
        val scanPrefix = StorageCodec.encodeScanPrefix(namespace, prefix, keyPrefix)
        val cappedLimit = limit.coerceIn(0, StorageCodec.MAX_BATCH_OPS)
        if (cappedLimit == 0) return emptyList()

        val snapshot = synchronized(lock) { HashMap(prefs.all) }
        val matched = ArrayList<Pair<String, Pair<ByteArray, Any?>>>()
        for ((fullKey, rawValue) in snapshot) {
            if (!fullKey.startsWith(scanPrefix)) continue
            val decodedKey = StorageCodec.decodeKey(namespace, fullKey, keyPrefix) ?: continue
            matched.add(fullKey to (decodedKey to rawValue))
        }
        matched.sortBy { it.first }

        val out = ArrayList<StorageEntry>(minOf(matched.size, cappedLimit))
        for (idx in 0 until minOf(matched.size, cappedLimit)) {
            val (_, pair) = matched[idx]
            val str = pair.second as? String
                ?: throw DirectException(WireCodec.ModStatus.CODEC.code, "storage entry is not a String envelope")
            out.add(StorageEntry(pair.first, StorageCodec.decodeValue(str)))
        }
        return out
    }

    override fun commitBatch(namespace: String, ops: List<StorageWriteOp>) {
        StorageCodec.validateNamespace(namespace)
        StorageCodec.validateBatch(ops)
        if (ops.isEmpty()) return

        val encodedOps = ArrayList<Pair<String, String?>>(ops.size)
        for (op in ops) {
            when (op) {
                is StorageWriteOp.Put -> encodedOps.add(
                    StorageCodec.encodeKey(namespace, op.key, keyPrefix) to StorageCodec.encodeValue(op.value),
                )
                is StorageWriteOp.Delete -> encodedOps.add(
                    StorageCodec.encodeKey(namespace, op.key, keyPrefix) to null,
                )
            }
        }

        synchronized(lock) {
            val editor = prefs.edit()
            for ((encodedKey, encodedValue) in encodedOps) {
                if (encodedValue != null) {
                    editor.putString(encodedKey, encodedValue)
                } else {
                    editor.remove(encodedKey)
                }
            }
            val committed = editor.commit()
            if (!committed) {
                throw DirectException(WireCodec.ModStatus.IO_ERROR.code, "SharedPreferences batch commit failed")
            }
        }
    }

    override fun clear(namespace: String): Int {
        val scope = StorageCodec.encodeNamespacePrefix(namespace, keyPrefix)
        synchronized(lock) {
            val keys = prefs.all.keys.filter { it.startsWith(scope) }
            if (keys.isEmpty()) return 0
            val editor = prefs.edit()
            for (k in keys) {
                editor.remove(k)
            }
            val committed = editor.commit()
            if (!committed) {
                throw DirectException(WireCodec.ModStatus.IO_ERROR.code, "SharedPreferences clear commit failed")
            }
            return keys.size
        }
    }

    /** Clears every entry in this host's isolated `SharedPreferences` file for clean teardown. */
    fun clearAllPreferences() {
        synchronized(lock) {
            prefs.edit().clear().commit()
        }
    }

    companion object {
        const val DEFAULT_PREFS_NAME: String = "io.github.nativeview.storage"
    }
}
