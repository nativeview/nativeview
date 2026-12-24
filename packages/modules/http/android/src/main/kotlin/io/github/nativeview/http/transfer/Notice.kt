package io.github.nativeview.http.transfer

import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.pm.ServiceInfo
import android.os.Build
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.work.ForegroundInfo
import io.github.nativeview.http.R
import io.github.nativeview.hybrid.TransferInfo

/** The progress notification of one transfer, which also keeps its worker in the foreground. */
internal class Notice(private val context: Context, private val title: String, key: String) {
    private val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    private var shownAt = 0L

    /** Android takes no foreground service with the number zero. */
    private val number = key.hashCode().let { if (it == 0) 1 else it }

    init {
        val channel = NotificationChannelCompat.Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_LOW)
            .setName(context.getString(R.string.nv_http_transfers)).build()
        NotificationManagerCompat.from(context).createNotificationChannel(channel)
    }

    fun foreground(info: TransferInfo): ForegroundInfo =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            ForegroundInfo(number, notification(info), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            ForegroundInfo(number, notification(info))
        }

    /**
     * Shows new progress, at most once a second. This replaces the service's notification without
     * starting the service again, which an app in the background may not do.
     */
    fun update(info: TransferInfo, isStopped: () -> Boolean) {
        val now = System.nanoTime()
        if (now - shownAt < INTERVAL_NANOS || isStopped()) return
        shownAt = now
        manager.notify(number, notification(info))
        // `WorkManager` removes the notification when it stops the worker, perhaps just before this one.
        if (isStopped()) manager.cancel(number)
    }

    private fun notification(info: TransferInfo): Notification {
        val total = info.totalBytes?.takeIf { it > 0 }
        val percent = total?.let { (info.bytesTransferred * 100 / it).toInt() } ?: 0
        return NotificationCompat.Builder(context, CHANNEL)
            .setContentTitle(title)
            .setSmallIcon(if (info.isUpload) android.R.drawable.stat_sys_upload else android.R.drawable.stat_sys_download)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setProgress(100, percent, total == null)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .build()
    }

    private companion object {
        const val CHANNEL = "nativeview-http-transfers"
        const val INTERVAL_NANOS = 1_000_000_000L
    }
}
