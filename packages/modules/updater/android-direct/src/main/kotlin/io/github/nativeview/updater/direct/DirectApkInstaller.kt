package io.github.nativeview.updater.direct

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import java.io.File
import java.io.FileInputStream

/**
 * Strictly opt-in Android direct APK sideload installer (`distribution = "direct"`).
 *
 * Uses `PackageInstaller.Session` + `FileProvider` + `canRequestPackageInstalls()`.
 * Never depend on this module for Google Play builds (use `packages/modules/updater/android/`).
 */
object DirectApkInstaller {
    const val ACTION_INSTALL_RESULT = "io.github.nativeview.updater.direct.INSTALL_RESULT"

    /** Returns `true` if this app is permitted to install sideloaded APKs. */
    fun canRequestPackageInstalls(context: Context): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            context.packageManager.canRequestPackageInstalls()
        } else {
            true
        }

    /** Creates the system Settings intent to grant "Install unknown apps" permission (API 26+). */
    fun createInstallPermissionIntent(context: Context): Intent =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Intent(
                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:${context.packageName}"),
            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        } else {
            Intent(Settings.ACTION_SECURITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }

    /** Resolves a `FileProvider` content URI for a verified staged APK file. */
    fun apkContentUri(context: Context, apkFile: File): Uri =
        FileProvider.getUriForFile(context, "${context.packageName}.nv.updater.fileprovider", apkFile)

    /**
     * Streams a signature-verified [apkFile] into a [PackageInstaller.Session], `fsync`s it, and
     * commits the session delivering status broadcasts via an explicit [BroadcastReceiver] intent
     * (required for `PendingIntent.FLAG_MUTABLE` on Android 14+ / API 34+).
     */
    fun installApkSession(
        context: Context,
        apkFile: File,
        receiverClass: Class<out BroadcastReceiver>,
        requestCode: Int = 0x4E57,
    ): Int {
        require(apkFile.isFile) { "APK file does not exist: ${apkFile.path}" }
        check(canRequestPackageInstalls(context)) { "REQUEST_INSTALL_PACKAGES permission not granted" }

        val installer = context.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(context.packageName)
            setSize(apkFile.length())
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
            }
        }
        val sessionId = installer.createSession(params)
        val session = installer.openSession(sessionId)
        try {
            session.openWrite("base.apk", 0L, apkFile.length()).use { out ->
                FileInputStream(apkFile).use { input -> input.copyTo(out, bufferSize = 65_536) }
                session.fsync(out)
            }
            val statusIntent = Intent(context, receiverClass).setAction(ACTION_INSTALL_RESULT)
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
            val pending = PendingIntent.getBroadcast(context, requestCode, statusIntent, flags)
            session.commit(pending.intentSender)
            return sessionId
        } catch (err: Throwable) {
            session.abandon()
            throw err
        } finally {
            session.close()
        }
    }

    /** Creates a fallback `ACTION_VIEW` install intent backed by [FileProvider]. */
    fun createViewInstallIntent(context: Context, apkFile: File): Intent =
        Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(apkContentUri(context, apkFile), "application/vnd.android.package-archive")
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
}
