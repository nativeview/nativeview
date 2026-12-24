package io.github.nativeview.filesystem

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.DocumentsContract
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AccessMode
import io.github.nativeview.hybrid.GrantState
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileNotFoundException
import java.io.FileOutputStream
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction

internal object AndroidFileIo {
    private sealed interface Target {
        data class Content(val uri: Uri, val raw: String) : Target
        data class Local(val file: File) : Target
    }

    private fun validateNonEmptyArg(value: String): Boolean =
        value.isNotEmpty() && !value.contains('\u0000')

    private fun isRfc3986Scheme(scheme: String): Boolean {
        if (scheme.isEmpty()) return false
        val first = scheme[0]
        if (first !in 'A'..'Z' && first !in 'a'..'z') return false
        for (i in 1 until scheme.length) {
            val c = scheme[i]
            val ok = (c in 'A'..'Z') || (c in 'a'..'z') || (c in '0'..'9') ||
                c == '+' || c == '-' || c == '.'
            if (!ok) return false
        }
        return true
    }

    private fun hexDigit(c: Char): Int = when (c) {
        in '0'..'9' -> c - '0'
        in 'a'..'f' -> c - 'a' + 10
        in 'A'..'F' -> c - 'A' + 10
        else -> -1
    }

    private fun strictPercentDecode(src: String): String? {
        val out = ByteArrayOutputStream(src.length)
        var i = 0
        while (i < src.length) {
            val ch = src[i]
            if (ch == '%') {
                if (i + 2 >= src.length) return null
                val hi = hexDigit(src[i + 1])
                val lo = hexDigit(src[i + 2])
                if (hi < 0 || lo < 0) return null
                val b = (hi shl 4) or lo
                if (b == 0) return null
                out.write(b)
                i += 3
                continue
            }
            if (ch == '\u0000') return null
            val bytes = ch.toString().toByteArray(Charsets.UTF_8)
            out.write(bytes)
            i += 1
        }
        val decoder = Charsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
        return try {
            decoder.decode(ByteBuffer.wrap(out.toByteArray())).toString()
        } catch (_: CharacterCodingException) {
            null
        }
    }

    private fun parseTarget(uri: String): Target {
        if (!validateNonEmptyArg(uri)) {
            throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty or NUL URI")
        }
        val sep = uri.indexOf("://")
        if (sep > 0 && isRfc3986Scheme(uri.substring(0, sep))) {
            val scheme = uri.substring(0, sep)
            if (scheme.equals("content", ignoreCase = true)) {
                val normalized = "content://${uri.substring(sep + 3)}"
                return Target.Content(Uri.parse(normalized), normalized)
            }
            if (!scheme.equals("file", ignoreCase = true)) {
                throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unsupported URI scheme: $uri")
            }
            val rest = uri.substring(sep + 3)
            val slash = rest.indexOf('/')
            if (slash < 0) {
                throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "file URI missing path")
            }
            val authority = rest.substring(0, slash)
            if (authority.isNotEmpty() && !authority.equals("localhost", ignoreCase = true)) {
                throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "non-local file URI authority")
            }
            val decoded = strictPercentDecode(rest.substring(slash))
                ?: throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "malformed file URI")
            if (decoded.isEmpty()) {
                throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty file URI path")
            }
            return Target.Local(File(decoded))
        }
        // Accept `File.toURI().toString()` single-slash `file:/path` form as well.
        if (uri.regionMatches(0, "file:/", 0, 6, ignoreCase = true) &&
            !uri.regionMatches(0, "file://", 0, 7, ignoreCase = true)
        ) {
            val decoded = strictPercentDecode(uri.substring(5))
                ?: throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "malformed file URI")
            if (decoded.isEmpty()) {
                throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty file URI path")
            }
            return Target.Local(File(decoded))
        }
        return Target.Local(File(uri))
    }

    private fun grantFlagsFor(mode: AccessMode): Int = when (mode) {
        AccessMode.Read -> Intent.FLAG_GRANT_READ_URI_PERMISSION
        AccessMode.ReadWrite ->
            Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
    }

    private fun isContentDirectory(context: Context, uri: Uri): Boolean {
        if (context.contentResolver.getType(uri) == DocumentsContract.Document.MIME_TYPE_DIR) {
            return true
        }
        return try {
            context.contentResolver.query(
                uri,
                arrayOf(DocumentsContract.Document.COLUMN_MIME_TYPE),
                null,
                null,
                null,
            )?.use { cursor ->
                if (cursor.moveToFirst()) {
                    cursor.getString(0) == DocumentsContract.Document.MIME_TYPE_DIR
                } else {
                    false
                }
            } ?: false
        } catch (_: Exception) {
            false
        }
    }

    fun readFile(context: Context, uri: String, onDone: (Int, ByteArray?) -> Unit) {
        try {
            when (val target = parseTarget(uri)) {
                is Target.Content -> {
                    val stream = context.contentResolver.openInputStream(target.uri)
                        ?: return onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
                    onDone(WireCodec.ModStatus.OK.code, stream.use { it.readBytes() })
                }
                is Target.Local -> {
                    val file = target.file
                    if (!file.exists()) {
                        return onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
                    }
                    if (file.isDirectory) {
                        return onDone(WireCodec.ModStatus.IO_ERROR.code, null)
                    }
                    onDone(WireCodec.ModStatus.OK.code, file.readBytes())
                }
            }
        } catch (e: DirectException) {
            onDone(e.statusCode(), null)
        } catch (_: FileNotFoundException) {
            onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code, null)
        } catch (_: UnsupportedOperationException) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
        } catch (_: IOException) {
            onDone(WireCodec.ModStatus.IO_ERROR.code, null)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
        }
    }

    fun writeFile(context: Context, uri: String, data: ByteArray, onDone: (Int) -> Unit) {
        try {
            when (val target = parseTarget(uri)) {
                is Target.Content -> {
                    val parsed = target.uri
                    val stream = try {
                        context.contentResolver.openOutputStream(parsed, "wt")
                    } catch (_: IllegalArgumentException) {
                        null
                    }
                    if (stream != null) {
                        stream.use {
                            it.write(data)
                            it.flush()
                        }
                        onDone(WireCodec.ModStatus.OK.code)
                    } else {
                        val pfd = context.contentResolver.openFileDescriptor(parsed, "rw")
                            ?: return onDone(WireCodec.ModStatus.NOT_FOUND.code)
                        pfd.use { desc ->
                            FileOutputStream(desc.fileDescriptor).use { fos ->
                                fos.channel.truncate(0L)
                                fos.write(data)
                                fos.flush()
                            }
                        }
                        onDone(WireCodec.ModStatus.OK.code)
                    }
                }
                is Target.Local -> {
                    val file = target.file
                    if (file.isDirectory) {
                        return onDone(WireCodec.ModStatus.IO_ERROR.code)
                    }
                    file.writeBytes(data)
                    onDone(WireCodec.ModStatus.OK.code)
                }
            }
        } catch (e: DirectException) {
            onDone(e.statusCode())
        } catch (_: FileNotFoundException) {
            onDone(WireCodec.ModStatus.NOT_FOUND.code)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code)
        } catch (_: UnsupportedOperationException) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code)
        } catch (_: IOException) {
            onDone(WireCodec.ModStatus.IO_ERROR.code)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
        }
    }

    fun deleteFile(context: Context, uri: String, onDone: (Int) -> Unit) {
        try {
            when (val target = parseTarget(uri)) {
                is Target.Content -> {
                    val parsed = target.uri
                    if (isContentDirectory(context, parsed)) {
                        return onDone(WireCodec.ModStatus.IO_ERROR.code)
                    }
                    val deleted = try {
                        DocumentsContract.deleteDocument(context.contentResolver, parsed)
                    } catch (_: IllegalArgumentException) {
                        context.contentResolver.delete(parsed, null, null) > 0
                    } catch (_: UnsupportedOperationException) {
                        context.contentResolver.delete(parsed, null, null) > 0
                    }
                    onDone(if (deleted) WireCodec.ModStatus.OK.code else WireCodec.ModStatus.NOT_FOUND.code)
                }
                is Target.Local -> {
                    val file = target.file
                    if (!file.exists()) {
                        return onDone(WireCodec.ModStatus.NOT_FOUND.code)
                    }
                    if (file.isDirectory) {
                        return onDone(WireCodec.ModStatus.IO_ERROR.code)
                    }
                    onDone(if (file.delete()) WireCodec.ModStatus.OK.code else WireCodec.ModStatus.IO_ERROR.code)
                }
            }
        } catch (e: DirectException) {
            onDone(e.statusCode())
        } catch (_: FileNotFoundException) {
            onDone(WireCodec.ModStatus.NOT_FOUND.code)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code)
        } catch (_: UnsupportedOperationException) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code)
        } catch (_: IOException) {
            onDone(WireCodec.ModStatus.IO_ERROR.code)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
        }
    }

    private fun hasContentAccess(context: Context, uri: Uri, mode: AccessMode): Boolean {
        val perm = context.contentResolver.persistedUriPermissions
            .firstOrNull { it.uri == uri || it.uri.toString() == uri.toString() }
        val hasRead = (perm?.isReadPermission == true) ||
            context.checkCallingOrSelfUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) ==
            PackageManager.PERMISSION_GRANTED
        if (mode == AccessMode.Read) return hasRead
        val hasWrite = (perm?.isWritePermission == true) ||
            context.checkCallingOrSelfUriPermission(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION) ==
            PackageManager.PERMISSION_GRANTED
        return hasRead && hasWrite
    }

    fun persistGrant(context: Context, uri: String, mode: AccessMode, onDone: (Int, String?) -> Unit) {
        try {
            when (val target = parseTarget(uri)) {
                is Target.Content -> {
                    context.contentResolver.takePersistableUriPermission(target.uri, grantFlagsFor(mode))
                    onDone(WireCodec.ModStatus.OK.code, target.raw)
                }
                is Target.Local -> {
                    val file = target.file
                    if (!file.exists()) {
                        return onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
                    }
                    val hasPerm = when (mode) {
                        AccessMode.Read -> file.canRead()
                        AccessMode.ReadWrite -> file.canRead() && file.canWrite()
                    }
                    if (!hasPerm) {
                        return onDone(WireCodec.ModStatus.PERMISSION_DENIED.code, null)
                    }
                    onDone(WireCodec.ModStatus.OK.code, file.canonicalPath)
                }
            }
        } catch (e: DirectException) {
            onDone(e.statusCode(), null)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code, null)
        } catch (_: UnsupportedOperationException) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
        } catch (_: IOException) {
            onDone(WireCodec.ModStatus.IO_ERROR.code, null)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
        }
    }

    fun resolveGrant(context: Context, token: String, onDone: (Int, String?) -> Unit) {
        try {
            when (val target = parseTarget(token)) {
                is Target.Content -> {
                    val found = context.contentResolver.persistedUriPermissions
                        .any { it.uri == target.uri || it.uri.toString() == target.raw }
                    if (found) onDone(WireCodec.ModStatus.OK.code, target.raw)
                    else onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
                }
                is Target.Local -> {
                    val file = target.file
                    if (!file.exists()) {
                        return onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
                    }
                    onDone(WireCodec.ModStatus.OK.code, file.canonicalPath)
                }
            }
        } catch (e: DirectException) {
            onDone(e.statusCode(), null)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code, null)
        } catch (_: IOException) {
            onDone(WireCodec.ModStatus.IO_ERROR.code, null)
        }
    }

    fun checkGrant(context: Context, uri: String, mode: AccessMode, onDone: (Int, GrantState?) -> Unit) {
        try {
            when (val target = parseTarget(uri)) {
                is Target.Content -> {
                    val state = if (hasContentAccess(context, target.uri, mode)) {
                        GrantState.Granted
                    } else {
                        GrantState.Prompt
                    }
                    onDone(WireCodec.ModStatus.OK.code, state)
                }
                is Target.Local -> {
                    val file = target.file
                    val ok = file.exists() && when (mode) {
                        AccessMode.Read -> file.canRead()
                        AccessMode.ReadWrite -> file.canRead() && file.canWrite()
                    }
                    onDone(WireCodec.ModStatus.OK.code, if (ok) GrantState.Granted else GrantState.Denied)
                }
            }
        } catch (e: DirectException) {
            onDone(e.statusCode(), null)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.OK.code, GrantState.Denied)
        }
    }

    fun requestGrant(context: Context, uri: String, mode: AccessMode, onDone: (Int, GrantState?) -> Unit) {
        try {
            when (val target = parseTarget(uri)) {
                is Target.Content -> {
                    val perm = context.contentResolver.persistedUriPermissions
                        .firstOrNull { it.uri == target.uri || it.uri.toString() == target.raw }
                    val persistedCovers = perm != null && when (mode) {
                        AccessMode.Read -> perm.isReadPermission
                        AccessMode.ReadWrite -> perm.isReadPermission && perm.isWritePermission
                    }
                    if (persistedCovers) {
                        return onDone(WireCodec.ModStatus.OK.code, GrantState.Granted)
                    }
                    try {
                        context.contentResolver.takePersistableUriPermission(target.uri, grantFlagsFor(mode))
                        onDone(WireCodec.ModStatus.OK.code, GrantState.Granted)
                    } catch (_: SecurityException) {
                        val state = if (hasContentAccess(context, target.uri, mode)) {
                            GrantState.Granted
                        } else {
                            GrantState.Prompt
                        }
                        onDone(WireCodec.ModStatus.OK.code, state)
                    } catch (_: IllegalArgumentException) {
                        onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
                    }
                }
                is Target.Local -> checkGrant(context, uri, mode, onDone)
            }
        } catch (e: DirectException) {
            onDone(e.statusCode(), null)
        }
    }

    fun releaseGrant(context: Context, token: String, onDone: (Int) -> Unit) {
        try {
            when (val target = parseTarget(token)) {
                is Target.Content -> {
                    val perm = context.contentResolver.persistedUriPermissions
                        .firstOrNull { it.uri == target.uri || it.uri.toString() == target.raw }
                        ?: return onDone(WireCodec.ModStatus.NOT_FOUND.code)
                    var heldFlags = 0
                    if (perm.isReadPermission) heldFlags = heldFlags or Intent.FLAG_GRANT_READ_URI_PERMISSION
                    if (perm.isWritePermission) heldFlags = heldFlags or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                    if (heldFlags != 0) {
                        context.contentResolver.releasePersistableUriPermission(perm.uri, heldFlags)
                    }
                    onDone(WireCodec.ModStatus.OK.code)
                }
                is Target.Local -> onDone(WireCodec.ModStatus.OK.code)
            }
        } catch (e: DirectException) {
            onDone(e.statusCode())
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code)
        } catch (_: UnsupportedOperationException) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
        }
    }
}
