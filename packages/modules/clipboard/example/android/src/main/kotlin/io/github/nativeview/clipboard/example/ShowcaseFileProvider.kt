package io.github.nativeview.clipboard.example

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import java.io.File
import java.io.FileNotFoundException

/**
 * Lightweight zero-AndroidX [ContentProvider] serving staged clipboard files from `cacheDir`
 * over `content://` URIs so [io.github.nativeview.clipboard.AndroidClipboardHost.writeImagePng]
 * and local file staging work on Android API 24+ without exposing `file://` URIs.
 */
class ShowcaseFileProvider : ContentProvider() {
    override fun onCreate(): Boolean = true

    override fun getType(uri: Uri): String {
        val last = uri.lastPathSegment?.lowercase() ?: ""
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
    ): Cursor? = null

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

        fun authority(context: Context): String = "${context.packageName}.provider"

        fun uriForFile(context: Context, file: File): Uri {
            val cacheRoot = context.cacheDir.canonicalFile
            val target = file.canonicalFile
            val relPath = if (target.path.startsWith(cacheRoot.path + File.separator)) {
                target.path.substring(cacheRoot.path.length + 1)
            } else {
                file.name
            }
            return Uri.Builder()
                .scheme("content")
                .authority(authority(context))
                .appendPath(CACHE_SEGMENT)
                .appendPath(relPath)
                .build()
        }

        internal fun resolveContainedFile(context: Context, uri: Uri): File {
            val segments = uri.pathSegments
            if (segments.size != 2 || segments[0] != CACHE_SEGMENT) {
                throw SecurityException("unsupported provider path: ${uri.path}")
            }
            val rel = segments[1]
            if (rel.isEmpty() || rel.contains('/') || rel.contains('\\') || rel == "." || rel == "..") {
                throw SecurityException("invalid provider file segment: $rel")
            }
            val cacheRoot = context.cacheDir.canonicalFile
            val candidate = File(cacheRoot, rel).canonicalFile
            if (!candidate.path.startsWith(cacheRoot.path + File.separator)) {
                throw SecurityException("path escapes cache directory: $rel")
            }
            return candidate
        }
    }
}
