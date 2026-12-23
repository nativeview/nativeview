package io.github.nativeview.filesystem

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AccessMode
import io.github.nativeview.hybrid.GrantState
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException

internal object AndroidFileIo {
    private fun validateNonEmptyArg(value: String): Boolean =
        value.isNotEmpty() && !value.contains('\u0000')

    private fun resolveLocalFile(uri: String): File? {
        if (uri.startsWith("file:")) {
            val parsedPath = Uri.parse(uri).path ?: return null
            if (parsedPath.isEmpty() || parsedPath.contains('\u0000')) return null
            return File(parsedPath)
        }
        val schemeIdx = uri.indexOf("://")
        if (schemeIdx >= 2) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unsupported URI scheme: $uri")
        }
        return File(uri)
    }

    private fun grantFlagsFor(mode: AccessMode): Int = when (mode) {
        AccessMode.Read -> Intent.FLAG_GRANT_READ_URI_PERMISSION
        AccessMode.ReadWrite ->
            Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
    }

    fun readFile(context: Context, uri: String, onDone: (Int, ByteArray?) -> Unit) {
        if (!validateNonEmptyArg(uri)) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        }
        try {
            if (uri.startsWith("content://")) {
                val stream = context.contentResolver.openInputStream(Uri.parse(uri))
                if (stream == null) {
                    onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
                    return
                }
                onDone(WireCodec.ModStatus.OK.code, stream.use { it.readBytes() })
            } else {
                val file = resolveLocalFile(uri)
                    ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
                if (!file.exists()) {
                    onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
                    return
                }
                onDone(WireCodec.ModStatus.OK.code, file.readBytes())
            }
        } catch (e: DirectException) {
            onDone(e.statusCode(), null)
        } catch (_: FileNotFoundException) {
            onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code, null)
        } catch (_: IOException) {
            onDone(WireCodec.ModStatus.IO_ERROR.code, null)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
        }
    }

    fun writeFile(context: Context, uri: String, data: ByteArray, onDone: (Int) -> Unit) {
        if (!validateNonEmptyArg(uri)) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
            return
        }
        try {
            if (uri.startsWith("content://")) {
                val parsed = Uri.parse(uri)
                val stream = try {
                    context.contentResolver.openOutputStream(parsed, "wt")
                } catch (_: IllegalArgumentException) {
                    context.contentResolver.openOutputStream(parsed, "w")
                } ?: return onDone(WireCodec.ModStatus.NOT_FOUND.code)
                stream.use {
                    it.write(data)
                    it.flush()
                }
                onDone(WireCodec.ModStatus.OK.code)
            } else {
                val file = resolveLocalFile(uri)
                    ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code)
                file.writeBytes(data)
                onDone(WireCodec.ModStatus.OK.code)
            }
        } catch (e: DirectException) {
            onDone(e.statusCode())
        } catch (_: FileNotFoundException) {
            onDone(WireCodec.ModStatus.NOT_FOUND.code)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code)
        } catch (_: IOException) {
            onDone(WireCodec.ModStatus.IO_ERROR.code)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
        }
    }

    fun deleteFile(context: Context, uri: String, onDone: (Int) -> Unit) {
        if (!validateNonEmptyArg(uri)) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
            return
        }
        try {
            if (uri.startsWith("content://")) {
                val parsed = Uri.parse(uri)
                val deleted = try {
                    DocumentsContract.deleteDocument(context.contentResolver, parsed)
                } catch (_: IllegalArgumentException) {
                    context.contentResolver.delete(parsed, null, null) > 0
                } catch (_: UnsupportedOperationException) {
                    context.contentResolver.delete(parsed, null, null) > 0
                }
                onDone(if (deleted) WireCodec.ModStatus.OK.code else WireCodec.ModStatus.NOT_FOUND.code)
            } else {
                val file = resolveLocalFile(uri)
                    ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code)
                if (!file.exists()) {
                    onDone(WireCodec.ModStatus.NOT_FOUND.code)
                    return
                }
                onDone(if (file.delete()) WireCodec.ModStatus.OK.code else WireCodec.ModStatus.IO_ERROR.code)
            }
        } catch (e: DirectException) {
            onDone(e.statusCode())
        } catch (_: FileNotFoundException) {
            onDone(WireCodec.ModStatus.NOT_FOUND.code)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code)
        } catch (_: IOException) {
            onDone(WireCodec.ModStatus.IO_ERROR.code)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
        }
    }

    fun persistGrant(context: Context, uri: String, mode: AccessMode, onDone: (Int, String?) -> Unit) {
        if (!validateNonEmptyArg(uri)) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        }
        try {
            if (uri.startsWith("content://")) {
                context.contentResolver.takePersistableUriPermission(Uri.parse(uri), grantFlagsFor(mode))
                onDone(WireCodec.ModStatus.OK.code, uri)
            } else {
                val file = resolveLocalFile(uri)
                    ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
                if (!file.exists()) {
                    onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
                    return
                }
                val hasPerm = when (mode) {
                    AccessMode.Read -> file.canRead()
                    AccessMode.ReadWrite -> file.canRead() && file.canWrite()
                }
                if (!hasPerm) {
                    onDone(WireCodec.ModStatus.PERMISSION_DENIED.code, null)
                    return
                }
                onDone(WireCodec.ModStatus.OK.code, file.canonicalPath)
            }
        } catch (e: DirectException) {
            onDone(e.statusCode(), null)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code, null)
        } catch (_: IOException) {
            onDone(WireCodec.ModStatus.IO_ERROR.code, null)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
        }
    }

    fun resolveGrant(context: Context, token: String, onDone: (Int, String?) -> Unit) {
        if (!validateNonEmptyArg(token)) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        }
        try {
            if (token.startsWith("content://")) {
                val found = context.contentResolver.persistedUriPermissions.any { it.uri.toString() == token }
                if (found) onDone(WireCodec.ModStatus.OK.code, token)
                else onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
            } else {
                val file = resolveLocalFile(token)
                    ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
                if (!file.exists()) {
                    onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
                    return
                }
                onDone(WireCodec.ModStatus.OK.code, file.canonicalPath)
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
        if (!validateNonEmptyArg(uri)) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        }
        try {
            if (uri.startsWith("content://")) {
                val perm = context.contentResolver.persistedUriPermissions
                    .firstOrNull { it.uri.toString() == uri }
                val state = if (perm == null) {
                    GrantState.Prompt
                } else {
                    val ok = when (mode) {
                        AccessMode.Read -> perm.isReadPermission
                        AccessMode.ReadWrite -> perm.isReadPermission && perm.isWritePermission
                    }
                    if (ok) GrantState.Granted else GrantState.Denied
                }
                onDone(WireCodec.ModStatus.OK.code, state)
            } else {
                val file = resolveLocalFile(uri)
                    ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
                val ok = file.exists() && when (mode) {
                    AccessMode.Read -> file.canRead()
                    AccessMode.ReadWrite -> file.canRead() && file.canWrite()
                }
                onDone(WireCodec.ModStatus.OK.code, if (ok) GrantState.Granted else GrantState.Denied)
            }
        } catch (e: DirectException) {
            onDone(e.statusCode(), null)
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.OK.code, GrantState.Denied)
        }
    }

    fun requestGrant(context: Context, uri: String, mode: AccessMode, onDone: (Int, GrantState?) -> Unit) {
        if (!validateNonEmptyArg(uri)) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        }
        if (uri.startsWith("content://")) {
            val existing = context.contentResolver.persistedUriPermissions
                .firstOrNull { it.uri.toString() == uri }
            if (existing != null) {
                val ok = when (mode) {
                    AccessMode.Read -> existing.isReadPermission
                    AccessMode.ReadWrite -> existing.isReadPermission && existing.isWritePermission
                }
                if (ok) {
                    onDone(WireCodec.ModStatus.OK.code, GrantState.Granted)
                    return
                }
            }
            try {
                context.contentResolver.takePersistableUriPermission(Uri.parse(uri), grantFlagsFor(mode))
                onDone(WireCodec.ModStatus.OK.code, GrantState.Granted)
            } catch (_: SecurityException) {
                onDone(WireCodec.ModStatus.OK.code, GrantState.Prompt)
            } catch (_: IllegalArgumentException) {
                onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            }
            return
        }
        checkGrant(context, uri, mode, onDone)
    }

    fun releaseGrant(context: Context, token: String, onDone: (Int) -> Unit) {
        if (!validateNonEmptyArg(token)) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
            return
        }
        try {
            if (token.startsWith("content://")) {
                val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                context.contentResolver.releasePersistableUriPermission(Uri.parse(token), flags)
                onDone(WireCodec.ModStatus.OK.code)
            } else {
                resolveLocalFile(token) ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code)
                onDone(WireCodec.ModStatus.OK.code)
            }
        } catch (e: DirectException) {
            onDone(e.statusCode())
        } catch (_: SecurityException) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code)
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
        }
    }
}
