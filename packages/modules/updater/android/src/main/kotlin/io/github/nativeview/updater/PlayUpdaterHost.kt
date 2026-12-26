package io.github.nativeview.updater

import android.app.Activity
import android.content.Context
import android.os.Build
import android.os.Looper
import android.util.Log
import com.google.android.play.core.appupdate.*
import com.google.android.play.core.install.InstallStateUpdatedListener
import com.google.android.play.core.install.model.*
import java.lang.ref.WeakReference
import java.util.concurrent.*
import java.util.concurrent.atomic.*

enum class BridgeLinkStatus { UNREGISTERED, LINKED, MISSING_NATIVE_LIB, REGISTRATION_FAILED }

class PlayUpdaterHost(
    context: Context,
    private val manager: AppUpdateManager = AppUpdateManagerFactory.create(context.applicationContext),
) {
    private val appContext = context.applicationContext
    private val listenerRegistered = AtomicBoolean(false)
    @Volatile private var activityRef: WeakReference<Activity>? = null
    @Volatile private var activeUpdateId = "play-in-app-update"
    @Volatile var onInstallStatusChanged: ((status: Int, downloaded: Long, total: Long) -> Unit)? = null
    @Volatile var onBridgeError: ((status: BridgeLinkStatus, error: Throwable?) -> Unit)? = null
    val bridgeLinkStatus: BridgeLinkStatus get() = UpdaterNativeBridge.linkStatus

    private val installListener = InstallStateUpdatedListener { state ->
        val dl = state.bytesDownloaded().coerceAtLeast(0L); val total = state.totalBytesToDownload().coerceAtLeast(0L)
        if (state.installStatus() == InstallStatus.DOWNLOADING || state.installStatus() == InstallStatus.DOWNLOADED) {
            UpdaterNativeBridge.reportProgress(activeUpdateId, dl, total, total > 0L)
        }
        onInstallStatusChanged?.invoke(state.installStatus(), dl, total)
    }

    fun attachActivity(activity: Activity?) { activityRef = activity?.let(::WeakReference) }
    fun detectInstallerPackage(): String? = detectInstallerPackage(appContext)
    fun isGooglePlayInstall(): Boolean = detectInstallerPackage() == PLAY_STORE_PACKAGE

    private fun isActionable(info: AppUpdateInfo): Boolean =
        info.installStatus() == InstallStatus.DOWNLOADED ||
            info.updateAvailability() == UpdateAvailability.DEVELOPER_TRIGGERED_UPDATE_IN_PROGRESS ||
            (info.updateAvailability() == UpdateAvailability.UPDATE_AVAILABLE &&
                (info.isUpdateTypeAllowed(AppUpdateType.FLEXIBLE) || info.isUpdateTypeAllowed(AppUpdateType.IMMEDIATE)))

    fun checkUpdate(onResult: (available: Boolean, info: AppUpdateInfo?, error: Throwable?) -> Unit) {
        manager.appUpdateInfo.addOnSuccessListener { info ->
            val ok = isActionable(info); if (ok) activeUpdateId = "play-${info.availableVersionCode()}"
            if (info.installStatus() == InstallStatus.DOWNLOADED) onInstallStatusChanged?.invoke(InstallStatus.DOWNLOADED, 0L, 0L)
            onResult(ok, info, null)
        }.addOnFailureListener { err -> onResult(false, null, err) }
    }

    fun startUpdateFlow(activity: Activity, immediate: Boolean, requestCode: Int = DEFAULT_REQUEST_CODE, onResult: ((Boolean) -> Unit)? = null) {
        manager.appUpdateInfo.addOnSuccessListener { info ->
            val started = startWithFreshInfo(activity, info, immediate, requestCode)
            onResult?.invoke(started)
        }.addOnFailureListener { onResult?.invoke(false) }
    }

    fun resumeIfInProgress(activity: Activity, requestCode: Int = DEFAULT_REQUEST_CODE, onResult: ((Boolean) -> Unit)? = null) {
        manager.appUpdateInfo.addOnSuccessListener { info ->
            val resumed = when {
                info.installStatus() == InstallStatus.DOWNLOADED -> { manager.completeUpdate(); true }
                info.updateAvailability() == UpdateAvailability.DEVELOPER_TRIGGERED_UPDATE_IN_PROGRESS ->
                    manager.startUpdateFlowForResult(info, activity, AppUpdateOptions.newBuilder(AppUpdateType.IMMEDIATE).build(), requestCode)
                else -> false
            }
            onResult?.invoke(resumed)
        }.addOnFailureListener { onResult?.invoke(false) }
    }

    private fun startWithFreshInfo(activity: Activity, info: AppUpdateInfo, immediate: Boolean, requestCode: Int): Boolean {
        if (info.installStatus() == InstallStatus.DOWNLOADED) { manager.completeUpdate(); return true }
        if (info.updateAvailability() == UpdateAvailability.DEVELOPER_TRIGGERED_UPDATE_IN_PROGRESS) {
            return manager.startUpdateFlowForResult(info, activity, AppUpdateOptions.newBuilder(AppUpdateType.IMMEDIATE).build(), requestCode)
        }
        val preferred = if (immediate) AppUpdateType.IMMEDIATE else AppUpdateType.FLEXIBLE
        val type = if (info.isUpdateTypeAllowed(preferred)) preferred
            else if (info.isUpdateTypeAllowed(AppUpdateType.IMMEDIATE)) AppUpdateType.IMMEDIATE
            else if (info.isUpdateTypeAllowed(AppUpdateType.FLEXIBLE)) AppUpdateType.FLEXIBLE else return false
        if (type == AppUpdateType.FLEXIBLE && listenerRegistered.compareAndSet(false, true)) manager.registerListener(installListener)
        return manager.startUpdateFlowForResult(info, activity, AppUpdateOptions.newBuilder(type).build(), requestCode)
    }

    fun completeUpdate() { manager.completeUpdate() }
    fun registerBridge(): Boolean { if (listenerRegistered.compareAndSet(false, true)) manager.registerListener(installListener); return UpdaterNativeBridge.registerHost(this) }
    fun unregisterBridge() { if (listenerRegistered.compareAndSet(true, false)) manager.unregisterListener(installListener); UpdaterNativeBridge.unregisterHost() }

    internal fun triggerStoreSheetFromNative(): Int { val act = activityRef?.get() ?: return -1; startUpdateFlow(act, false); return 0 }
    internal fun checkStoreUpdateFromNative(): Int {
        if (Looper.myLooper() == Looper.getMainLooper()) return -1
        val latch = CountDownLatch(1); val result = AtomicInteger(-1)
        manager.appUpdateInfo.addOnSuccessListener { info ->
            val ok = isActionable(info); if (ok) activeUpdateId = "play-${info.availableVersionCode()}"
            result.set(if (ok) 1 else 0); latch.countDown()
        }.addOnFailureListener { latch.countDown() }
        latch.await(5L, TimeUnit.SECONDS); return result.get()
    }

    companion object {
        const val PLAY_STORE_PACKAGE = "com.android.vending"
        const val DEFAULT_REQUEST_CODE = 0x4E56
        fun detectInstallerPackage(context: Context): String? = try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) context.packageManager.getInstallSourceInfo(context.packageName).installingPackageName
            else @Suppress("DEPRECATION") context.packageManager.getInstallerPackageName(context.packageName)
        } catch (_: Throwable) { null }
    }
}

object UpdaterNativeBridge {
    private const val TAG = "NvUpdaterBridge"
    @Volatile private var activeHost: PlayUpdaterHost? = null
    @Volatile var linkStatus: BridgeLinkStatus = BridgeLinkStatus.UNREGISTERED; private set

    private fun fail(status: BridgeLinkStatus, msg: String, err: Throwable? = null) {
        linkStatus = status; runCatching { Log.e(TAG, msg, err) }; activeHost?.onBridgeError?.invoke(status, err)
    }

    fun registerHost(host: PlayUpdaterHost): Boolean { activeHost = host; return try { val rc = nativeRegisterBridge(); if (rc == 0) { linkStatus = BridgeLinkStatus.LINKED; true } else { fail(BridgeLinkStatus.REGISTRATION_FAILED, "nativeRegisterBridge rc=$rc"); false } } catch (err: UnsatisfiedLinkError) { fail(BridgeLinkStatus.MISSING_NATIVE_LIB, "Updater JNI symbols unavailable", err); false } }
    fun unregisterHost() { try { nativeUnregisterBridge() } catch (err: UnsatisfiedLinkError) { fail(BridgeLinkStatus.MISSING_NATIVE_LIB, "nativeUnregisterBridge unavailable", err) }; activeHost = null; if (linkStatus == BridgeLinkStatus.LINKED) linkStatus = BridgeLinkStatus.UNREGISTERED }
    fun reportProgress(updateId: String, bytesDownloaded: Long, totalBytes: Long, hasTotal: Boolean) { try { nativeReportProgress(updateId, bytesDownloaded, totalBytes, hasTotal, false) } catch (err: UnsatisfiedLinkError) { fail(BridgeLinkStatus.MISSING_NATIVE_LIB, "nativeReportProgress unavailable", err) } }

    private inline fun callConfigHook(name: String, block: () -> Int): Boolean = try {
        val rc = block(); if (rc != 0) runCatching { Log.e(TAG, "$name failed rc=$rc") }; rc == 0
    } catch (err: UnsatisfiedLinkError) { fail(BridgeLinkStatus.MISSING_NATIVE_LIB, "$name unavailable", err); false }
    fun setEmbeddedConfigJson(bytes: ByteArray): Boolean = callConfigHook("nativeSetEmbeddedConfigJson") { nativeSetEmbeddedConfigJson(bytes) }
    fun setDefaultDataDir(path: String): Boolean = callConfigHook("nativeSetDefaultDataDir") { nativeSetDefaultDataDir(path) }
    @JvmStatic fun onNativeCheckStoreUpdate(): Int = activeHost?.checkStoreUpdateFromNative() ?: -1
    @JvmStatic fun onNativePresentStoreSheet(): Int = activeHost?.triggerStoreSheetFromNative() ?: -1
    private external fun nativeRegisterBridge(): Int; private external fun nativeUnregisterBridge(): Int
    private external fun nativeReportProgress(id: String, downloaded: Long, total: Long, hasTotal: Boolean, isDelta: Boolean): Int
    private external fun nativeSetEmbeddedConfigJson(bytes: ByteArray): Int; private external fun nativeSetDefaultDataDir(path: String): Int
}
