package io.github.nativeview.fonts

import android.content.Context
import android.graphics.Typeface
import android.graphics.fonts.SystemFonts
import android.os.Build
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

/** Dynamic Typeface.Builder font registry for Android Views and Jetpack Compose hosts. */
class AndroidFontsHost(private val context: Context) : FontsProvider, AutoCloseable {
    private data class Entry(val info: RegisteredFont, val typeface: Typeface, val tempFile: File?)
    private val entries = ConcurrentHashMap<Int, Entry>()
    private val byFamily = ConcurrentHashMap<String, Typeface>()
    private val nextHandle = AtomicInteger(1)

    /** Resolves a dynamically registered Typeface by family name. */
    fun resolveTypeface(family: String): Typeface? = byFamily[family]

    private fun buildTypeface(file: File): Typeface =
        if (Build.VERSION.SDK_INT >= 26) Typeface.Builder(file).build()
        else Typeface.createFromFile(file)

    override fun capabilities(surfaceToken: Long) = FontCapabilities(
        registerBytes = true, registerFile = true, unregister = true, systemFamilies = true,
    )

    override fun registerBytes(
        surfaceToken: Long, requestId: Long, family: String, data: ByteArray,
        onDone: (Int, RegisteredFont?) -> Unit,
    ) {
        if (data.size < 12) { onDone(ModStatus.CODEC.code, null); return }
        val dir = File(context.cacheDir, "nv-fonts").apply { mkdirs() }
        val handle = nextHandle.getAndIncrement()
        val file = File(dir, "font-$handle.ttf")
        try {
            file.writeBytes(data)
            val tf = buildTypeface(file)
            val name = family.trim().ifEmpty { "Font-$handle" }
            val style = if (tf.isItalic) FontStyle.Italic else FontStyle.Normal
            val weight = if (Build.VERSION.SDK_INT >= 28) tf.weight else if (tf.isBold) 700 else 400
            val info = RegisteredFont(handle, name, weight, style, false)
            entries[handle] = Entry(info, tf, file)
            byFamily[name] = tf
            onDone(ModStatus.OK.code, info)
        } catch (_: Exception) {
            file.delete()
            onDone(ModStatus.CODEC.code, null)
        }
    }

    override fun registerFile(
        surfaceToken: Long, requestId: Long, family: String, path: String,
        onDone: (Int, RegisteredFont?) -> Unit,
    ) {
        val file = File(path.trim())
        if (path.isBlank()) { onDone(ModStatus.INVALID_ARG.code, null); return }
        if (!file.isFile) { onDone(ModStatus.NOT_FOUND.code, null); return }
        try {
            val tf = buildTypeface(file)
            val handle = nextHandle.getAndIncrement()
            val name = family.trim().ifEmpty { file.nameWithoutExtension }
            val style = if (tf.isItalic) FontStyle.Italic else FontStyle.Normal
            val weight = if (Build.VERSION.SDK_INT >= 28) tf.weight else if (tf.isBold) 700 else 400
            val info = RegisteredFont(handle, name, weight, style, false)
            entries[handle] = Entry(info, tf, null)
            byFamily[name] = tf
            onDone(ModStatus.OK.code, info)
        } catch (_: Exception) {
            onDone(ModStatus.CODEC.code, null)
        }
    }

    override fun unregister(surfaceToken: Long, handle: Int) {
        val victim = entries.remove(handle) ?: throw DirectException(ModStatus.NOT_FOUND.code, "font handle not found")
        byFamily.remove(victim.info.family, victim.typeface)
        victim.tempFile?.delete()
    }

    override fun listRegistered(surfaceToken: Long): List<RegisteredFont> = entries.values.map { it.info }

    override fun listSystemFamilies(surfaceToken: Long): List<String> {
        val names = sortedSetOf<String>()
        if (Build.VERSION.SDK_INT >= 29) {
            SystemFonts.getAvailableFonts().forEach { font ->
                font.file?.nameWithoutExtension?.let { names.add(it) }
            }
        }
        File("/system/fonts").listFiles()?.forEach { f ->
            if (f.extension.lowercase() in setOf("ttf", "otf", "ttc")) names.add(f.nameWithoutExtension)
        }
        return names.toList()
    }

    override fun close() {
        entries.values.forEach { it.tempFile?.delete() }
        entries.clear(); byFamily.clear()
    }
}
