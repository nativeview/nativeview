package io.github.nativeview.app_lifecycle

import android.content.Context
import androidx.concurrent.futures.CallbackToFutureAdapter
import androidx.work.ListenableWorker
import androidx.work.WorkerParameters
import com.google.common.util.concurrent.ListenableFuture
import io.github.nativeview.hybrid.BackgroundTaskKind

class LifecycleBackgroundWorker(appContext: Context, params: WorkerParameters) : ListenableWorker(appContext, params) {
    @Volatile private var executionId: Long = 0L
    @Volatile private var taskId: String = ""
    @Volatile private var kind: BackgroundTaskKind = BackgroundTaskKind.AppRefresh

    override fun startWork(): ListenableFuture<Result> = CallbackToFutureAdapter.getFuture { completer ->
        val host = AndroidAppLifecycleHost.activeHost
        val id = inputData.getString(AndroidAppLifecycleHost.KEY_TASK_ID).orEmpty()
        val resolved = if (inputData.getInt(AndroidAppLifecycleHost.KEY_TASK_KIND, 1) == 2) BackgroundTaskKind.Processing else BackgroundTaskKind.AppRefresh
        taskId = id
        kind = resolved
        if (host == null || id.isEmpty()) {
            completer.set(Result.retry())
            return@getFuture "nv.app_lifecycle.deferred"
        }
        executionId = host.beginWorkerExecution(id, resolved, completer)
        "nv.app_lifecycle.$id"
    }

    override fun onStopped() {
        val id = executionId
        if (id != 0L) AndroidAppLifecycleHost.activeHost?.expireWorkerExecution(id, taskId, kind)
        super.onStopped()
    }
}
