package io.github.nativeview.updater

import android.app.Activity
import android.content.Context
import android.os.Build
import com.google.android.play.core.appupdate.AppUpdateInfo
import com.google.android.play.core.appupdate.AppUpdateManager
import com.google.android.play.core.appupdate.AppUpdateManagerFactory
import com.google.android.play.core.appupdate.AppUpdateOptions
import com.google.android.play.core.install.InstallStateUpdatedListener
import com.google.android.play.core.install.model.AppUpdateType
import com.google.android.play.core.install.model.InstallStatus
import com.google.android.play.core.install.model.UpdateAvailability
import java.lang.ref.WeakReference
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Play-Store-compliant Android updater leaf wrapping Google Play In-App Updates (`FLEXIBLE` &
 * `IMMEDIATE`) and streaming download progress into Rust `update_progress` via [UpdaterNativeBridge].
 * Strictly Play-only (sideload APK installation lives in the separate opt-in `android-direct` module).
 */
class PlayUpdaterHost(
    context: Context,
    private val manager: AppUpdateManager = AppUpdateManagerFactory.create(context.applicationContext),
) {
    private val appContext = context.applicationContext
    private val listenerRegistered = AtomicBoolean(false)
    @Volatile private var activityRef: WeakReference<Activity>? = null
    @Volatile private var lastUpdateInfo: AppUpdateInfo? = null
    @Volatile private var activeUpdateId = "play-in-app-update"
    @Volatile var onInstallStatusChanged: ((status: Int, downloaded: Long, total: Long) -> Unit)? = null

    private val installListener = InstallStateUpdatedListener { state ->
        val dl = state.bytesDownloaded().coerceAtLeast(0L)
        val total = state.totalBytesToDownload().coerceAtLeast(0L)
        if (state.installStatus() == InstallStatus.DOWNLOADING || state.installStatus() == InstallStatus.DOWNLOADED) {
            UpdaterNativeBridge.reportProgress(activeUpdateId, dl, total, total > 0L)
        }
        onInstallStatusChanged?.invoke(state.installStatus(), dl, total)
    }

    fun attachActivity(activity: Activity?) { activityRef = activity?.let(::WeakReference) }
    fun detectInstallerPackage(): String? = detectInstallerPackage(appContext)
    fun isGooglePlayInstall(): Boolean = detectInstallerPackage() == PLAY_STORE_PACKAGE

    fun checkUpdate(onResult: (available: Boolean, info: AppUpdateInfo?, error: Throwable?) -> Unit) {
        manager.appUpdateInfo
            .addOnSuccessListener { info ->
                lastUpdateInfo = info
                val ok = info.updateAvailability() == UpdateAvailability.UPDATE_AVAILABLE &&
                    (info.isUpdateTypeAllowed(AppUpdateType.FLEXIBLE) || info.isUpdateTypeAllowed(AppUpdateType.IMMEDIATE))
                if (ok) activeUpdateId = "play-${info.availableVersionCode()}"
                onResult(ok, info, null)
            }
            .addOnFailureListener { err -> onResult(false, null, err) }
    }

    fun startUpdateFlow(activity: Activity, info: AppUpdateInfo, immediate: Boolean, requestCode: Int = DEFAULT_REQUEST_CODE): Boolean {
        val type = if (immediate) AppUpdateType.IMMEDIATE else AppUpdateType.FLEXIBLE
        if (!info.isUpdateTypeAllowed(type)) return false
        if (!immediate && listenerRegistered.compareAndSet(false, true)) manager.registerListener(installListener)
        return manager.startUpdateFlowForResult(info, activity, AppUpdateOptions.newBuilder(type).build(), requestCode)
    }

    fun completeUpdate() { manager.completeUpdate() }

    fun registerBridge(): Boolean {
        if (listenerRegistered.compareAndSet(false, true)) manager.registerListener(installListener)
        return UpdaterNativeBridge.registerHost(this)
    }

    fun unregisterBridge() {
        if (listenerRegistered.compareAndSet(true, false)) manager.unregisterListener(installListener)
        UpdaterNativeBridge.unregisterHost()
    }

    internal fun triggerStoreSheetFromNative(): Int {
        val act = activityRef?.get() ?: return -1
        val info = lastUpdateInfo ?: return -1
        return if (startUpdateFlow(act, info, !info.isUpdateTypeAllowed(AppUpdateType.FLEXIBLE))) 0 else -1
    }

    internal fun checkStoreUpdateFromNative(): Int =
        if (lastUpdateInfo?.updateAvailability() == UpdateAvailability.UPDATE_AVAILABLE) 1 else 0

    companion object {
        const val PLAY_STORE_PACKAGE = "com.android.vending"
        const val DEFAULT_REQUEST_CODE = 0x4E56

        fun detectInstallerPackage(context: Context): String? = try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                context.packageManager.getInstallSourceInfo(context.packageName).installingPackageName
            } else {
                @Suppress("DEPRECATION")
                context.packageManager.getInstallerPackageName(context.packageName)
            }
        } catch (_: Throwable) { null }
    }
}

object UpdaterNativeBridge {
    @Volatile private var activeHost: PlayUpdaterHost? = null

    fun registerHost(host: PlayUpdaterHost): Boolean {
        activeHost = host
        return try { nativeRegisterBridge() == 0 } catch (_: UnsatisfiedLinkError) { false }
    }

    fun unregisterHost() {
        activeHost = null
        try { nativeUnregisterBridge() } catch (_: UnsatisfiedLinkError) {}
    }

    fun reportProgress(updateId: String, bytesDownloaded: Long, totalBytes: Long, hasTotal: Boolean) {
        try { nativeReportProgress(updateId, bytesDownloaded, totalBytes, hasTotal, false) } catch (_: UnsatisfiedLinkError) {}
    }

    @JvmStatic fun onNativeCheckStoreUpdate(): Int = activeHost?.checkStoreUpdateFromNative() ?: -1
    @JvmStatic fun onNativePresentStoreSheet(): Int = activeHost?.triggerStoreSheetFromNative() ?: -1

    private external fun nativeRegisterBridge(): Int
    private external fun nativeUnregisterBridge(): Int
    private external fun nativeReportProgress(id: String, downloaded: Long, total: Long, hasTotal: Boolean, isDelta: Boolean): Int
}
