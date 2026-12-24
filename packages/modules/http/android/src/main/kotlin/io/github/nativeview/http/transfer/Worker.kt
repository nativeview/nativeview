package io.github.nativeview.http.transfer

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import io.github.nativeview.http.PlatformEngine
import io.github.nativeview.http.StopCause
import io.github.nativeview.http.StopSignal
import io.github.nativeview.http.Workers
import io.github.nativeview.hybrid.TransferInfo
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

/** Runs one background transfer, also in a process that `WorkManager` started for it. */
internal class TransferWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result {
        val transfers = PlatformEngine.get(applicationContext).transfers
        // Without an entry the transfer was cancelled or acknowledged in the meantime.
        val transfer = inputData.getString(Background.KEY)?.let(transfers::byKey) ?: return Result.success()
        val notice = transfer.spec.background?.notificationTitle?.let { Notice(applicationContext, it, transfer.spec.key) }
            ?.takeIf { show(it, transfer.info) }
        // Belongs to this attempt alone, so a stop holds even when the run has not begun yet.
        val signal = StopSignal()
        val again = suspendCancellableCoroutine { waiting ->
            waiting.invokeOnCancellation { signal.raise(StopCause.Suspended) }
            Workers.unbounded.execute {
                waiting.resume(transfers.run(transfer, signal) { info -> notice?.update(info, ::isStopped) })
            }
        }
        return if (again) Result.retry() else Result.success()
    }

    /** False when Android does not let the worker into the foreground; the transfer then runs without it. */
    private suspend fun show(notice: Notice, info: TransferInfo): Boolean = try {
        setForeground(notice.foreground(info))
        true
    } catch (e: CancellationException) {
        throw e
    } catch (_: IllegalStateException) {
        // The app is in the background, or has used up its time for such services (Android 12 and 15).
        false
    } catch (_: SecurityException) {
        false
    }
}
