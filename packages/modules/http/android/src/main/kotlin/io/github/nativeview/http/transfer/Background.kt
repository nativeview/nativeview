package io.github.nativeview.http.transfer

import android.content.Context
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequest
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.workDataOf
import java.util.concurrent.TimeUnit

/** Hands background transfers to `WorkManager`, which runs them without the app. */
internal class Background(private val context: Context) {
    /** Fails when the app has disabled `WorkManager`, before anything depends on it. */
    fun prepare() {
        WorkManager.getInstance(context)
    }

    /** Keeps work that is already scheduled for the transfer. */
    fun schedule(spec: TransferSpec) {
        WorkManager.getInstance(context).enqueueUniqueWork(name(spec), ExistingWorkPolicy.KEEP, request(spec))
    }

    fun cancel(spec: TransferSpec) {
        WorkManager.getInstance(context).cancelUniqueWork(name(spec))
    }

    companion object {
        const val KEY = "transfer"
        const val TAG = "nativeview-http"

        fun name(spec: TransferSpec) = "$TAG:${spec.key}"

        fun request(spec: TransferSpec): OneTimeWorkRequest {
            val options = checkNotNull(spec.background)
            val work = OneTimeWorkRequestBuilder<TransferWorker>()
                .setInputData(workDataOf(KEY to spec.key))
                .setConstraints(constraints(spec))
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 10, TimeUnit.SECONDS)
                .addTag(TAG)
            spec.session.backgroundSessionId?.let { work.addTag("$TAG:$it") }
            val delay = options.earliestBeginUnixMs?.let { it - System.currentTimeMillis() } ?: 0
            if (delay > 0) work.setInitialDelay(delay, TimeUnit.MILLISECONDS)
            return work.build()
        }

        private fun constraints(spec: TransferSpec): Constraints {
            val options = checkNotNull(spec.background)
            val unmetered = options.requiresUnmetered || !spec.constraints.allowsExpensive
            val constraints = Constraints.Builder()
                .setRequiresCharging(options.requiresCharging)
                .setRequiresBatteryNotLow(options.discretionary)
            if (spec.constraints.allowsCellular) {
                return constraints.setRequiredNetworkType(if (unmetered) NetworkType.UNMETERED else NetworkType.CONNECTED).build()
            }
            // Any of these transports will do. A VPN over one of them reports both, and requests exclude it by default.
            val network = NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .removeCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET)
                .addTransportType(NetworkCapabilities.TRANSPORT_BLUETOOTH)
            if (unmetered) network.addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
            // Android 8.1 and older cannot name a transport; unmetered is the closest stricter rule.
            return constraints.setRequiredNetworkRequest(network.build(), NetworkType.UNMETERED).build()
        }
    }
}
