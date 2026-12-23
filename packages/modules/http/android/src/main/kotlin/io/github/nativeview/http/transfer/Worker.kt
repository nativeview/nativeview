package io.github.nativeview.http.transfer

import android.content.Context
import android.content.pm.ServiceInfo
import android.os.Build
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.work.CoroutineWorker
import androidx.work.ForegroundInfo
import androidx.work.WorkerParameters
import io.github.nativeview.http.PlatformEngine
import io.github.nativeview.http.R
import io.github.nativeview.http.Workers
import io.github.nativeview.hybrid.TransferInfo
import kotlinx.coroutines.suspendCancellableCoroutine
import java.util.concurrent.atomic.AtomicLong
import kotlin.coroutines.resume

/** Runs one background transfer, also in a process that `WorkManager` started for it. */
internal class TransferWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result {
        val transfers = PlatformEngine.get(applicationContext).transfers
        // Without an entry the transfer was cancelled or acknowledged in the meantime.
        val transfer = inputData.getString(Background.KEY)?.let(transfers::byKey) ?: return Result.success()
        val title = transfer.spec.background?.notificationTitle
        if (title != null) {
            try {
                setForeground(notice(title, transfer.info))
            } catch (_: IllegalStateException) {
                // Android 12 forbids this to apps in the background; the transfer runs without it.
            }
            val shownAt = AtomicLong()
            transfer.onShown = { info ->
                val now = System.nanoTime()
                val last = shownAt.get()
                if (now - last >= NOTICE_NANOS && shownAt.compareAndSet(last, now)) setForegroundAsync(notice(title, info))
            }
        }
        try {
            val again = suspendCancellableCoroutine { waiting ->
                waiting.invokeOnCancellation { transfer.suspendRun() }
                Workers.unbounded.execute { waiting.resume(transfers.run(transfer)) }
            }
            return if (again) Result.retry() else Result.success()
        } finally {
            transfer.onShown = null
        }
    }

    private fun notice(title: String, info: TransferInfo): ForegroundInfo {
        val channel = NotificationChannelCompat.Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_LOW)
            .setName(applicationContext.getString(R.string.nv_http_transfers)).build()
        NotificationManagerCompat.from(applicationContext).createNotificationChannel(channel)
        val total = info.totalBytes?.takeIf { it > 0 }
        val percent = total?.let { (info.bytesTransferred * 100 / it).toInt() } ?: 0
        val icon = if (info.isUpload) android.R.drawable.stat_sys_upload else android.R.drawable.stat_sys_download
        val notification = NotificationCompat.Builder(applicationContext, CHANNEL)
            .setContentTitle(title)
            .setSmallIcon(icon)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setProgress(100, percent, total == null)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .build()
        val number = inputData.getString(Background.KEY).hashCode()
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            ForegroundInfo(number, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            ForegroundInfo(number, notification)
        }
    }

    private companion object {
        const val CHANNEL = "nativeview-http-transfers"
        const val NOTICE_NANOS = 1_000_000_000L
    }
}
