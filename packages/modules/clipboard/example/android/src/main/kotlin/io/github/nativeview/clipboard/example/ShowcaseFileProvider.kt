package io.github.nativeview.clipboard.example

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.util.Locale

/**
 * Lightweight zero-AndroidX [ContentProvider] serving staged clipboard files strictly from
 * `cacheDir/nv_clipboard` over `content://` URIs so
 * [io.github.nativeview.clipboard.AndroidClipboardHost.writeImagePng] and local file staging
 * work on Android API 24+ without exposing `file://` URIs or sibling cache directories.
 */
class ShowcaseFileProvider : ContentProvider() {
    override fun onCreate(): Boolean = true

    override fun getType(uri: Uri): String {
        val last = uri.lastPathSegment?.lowercase(Locale.ROOT) ?: ""
        return when {
            last.endsWith(".png") -> "image/png"
            last.endsWith(".txt") -> "text/plain"
            last.endsWith(".pdf") -> "application/pdf"
            else -> "application/octet-stream"
        }
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") {
            throw SecurityException("ShowcaseFileProvider only permits read-only access")
        }
        val ctx = context ?: throw FileNotFoundException("provider context unavailable")
        val target = resolveContainedFile(ctx, uri)
        if (!target.isFile) {
            throw FileNotFoundException("staged file not found: ${target.name}")
        }
        return ParcelFileDescriptor.open(target, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?,
    ): Cursor {
        val ctx = context ?: throw IllegalStateException("provider context unavailable")
        val target = resolveContainedFile(ctx, uri)
        val columns = projection?.takeIf { it.isNotEmpty() }
            ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val cursor = MatrixCursor(columns, 1)
        if (target.isFile) {
            val values = Array<Any?>(columns.size) { idx ->
                when (columns[idx]) {
                    OpenableColumns.DISPLAY_NAME -> target.name
                    OpenableColumns.SIZE -> target.length()
                    else -> null
                }
            }
            cursor.addRow(values)
        }
        return cursor
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = 0

    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<out String>?,
    ): Int = 0

    companion object {
        const val CACHE_SEGMENT = "cache"
        const val STAGING_SUBDIR = "nv_clipboard"

        fun authority(context: Context): String = "${context.packageName}.provider"

        fun stagingDir(context: Context): File = File(context.cacheDir, STAGING_SUBDIR)

        private fun hasControlOrNul(value: String): Boolean =
            value.any { ch -> ch == '\u0000' || ch.code < 0x20 || ch.code == 0x7F }

        fun uriForFile(context: Context, file: File): Uri {
            if (hasControlOrNul(file.path)) {
                throw SecurityException("clipboard staging path contains control characters")
            }
            val stagingRoot: File
            val target: File
            try {
                stagingRoot = stagingDir(context).canonicalFile
                target = file.canonicalFile
            } catch (e: IOException) {
                throw SecurityException("failed to canonicalize clipboard staging path: ${e.message}", e)
            }
            val prefix = stagingRoot.path + File.separator
            if (!target.path.startsWith(prefix)) {
                throw SecurityException("file escapes clipboard staging directory: ${file.path}")
            }
            val rel = target.path.substring(prefix.length)
            if (rel.isEmpty() || rel.contains('/') || rel.contains('\\') || rel == "." || rel == ".." || hasControlOrNul(rel)) {
                throw SecurityException("nested or invalid clipboard staging path: $rel")
            }
            return Uri.Builder()
                .scheme("content")
                .authority(authority(context))
                .appendPath(CACHE_SEGMENT)
                .appendPath(rel)
                .build()
        }

        internal fun resolveContainedFile(context: Context, uri: Uri): File {
            if (uri.scheme != "content") {
                throw SecurityException("unsupported URI scheme: ${uri.scheme}")
            }
            val expectedAuthority = authority(context)
            if (uri.authority != expectedAuthority) {
                throw SecurityException("unsupported provider authority: ${uri.authority}")
            }
            val segments = uri.pathSegments
            if (segments.size != 2 || segments[0] != CACHE_SEGMENT) {
                throw SecurityException("unsupported provider path: ${uri.path}")
            }
            val rel = segments[1]
            if (rel.isEmpty() || rel.contains('/') || rel.contains('\\') || rel == "." || rel == ".." || hasControlOrNul(rel)) {
                throw SecurityException("invalid provider file segment: $rel")
            }
            val stagingRoot: File
            val candidate: File
            try {
                stagingRoot = stagingDir(context).canonicalFile
                candidate = File(stagingRoot, rel).canonicalFile
            } catch (e: IOException) {
                throw SecurityException("failed to canonicalize provider file: ${e.message}", e)
            }
            val prefix = stagingRoot.path + File.separator
            if (!candidate.path.startsWith(prefix) || candidate.parentFile != stagingRoot) {
                throw SecurityException("path escapes clipboard staging directory: $rel")
            }
            return candidate
        }
    }
}
