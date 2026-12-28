package io.github.nativeview.app_lifecycle

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.concurrent.futures.CallbackToFutureAdapter.Completer
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import androidx.work.*
import io.github.nativeview.hybrid.*
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

class AndroidAppLifecycleHost(
    context: Context,
    private val onStateChanged: (LifecycleSnapshot) -> Unit = {},
    private val onPageTransition: (PageTransitionEvent) -> Unit = {},
    private val onBackgroundTask: (BackgroundTaskEvent) -> Unit = {},
) : AppLifecycleProvider, DefaultLifecycleObserver, AutoCloseable {

    companion object {
        const val WORK_TAG = "nv.app_lifecycle"
        const val KEY_TASK_ID = "nv_task_id"
        const val KEY_TASK_KIND = "nv_task_kind"
        @Volatile internal var activeHost: AndroidAppLifecycleHost? = null
    }

    private val appContext = context.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private val nextGuardId = AtomicLong(1L)
    private val nextExecId = AtomicLong(1L)
    private val guards = ConcurrentHashMap<Long, String>()
    private val activeCompletions = ConcurrentHashMap<Long, Completer<ListenableWorker.Result>>()
    @Volatile private var closed = false
    @Volatile private var current = LifecycleSnapshot(AppState.Active, VisibilityState.Visible, false, false, 0)

    init {
        activeHost = this
        mainHandler.post { if (!closed) ProcessLifecycleOwner.get().lifecycle.addObserver(this) }
        onStateChanged(current)
    }

    override fun onStart(owner: LifecycleOwner) = updateState(AppState.Inactive, VisibilityState.Visible, PageTransitionKind.PageShow)
    override fun onResume(owner: LifecycleOwner) = updateState(AppState.Active, VisibilityState.Visible, null)
    override fun onPause(owner: LifecycleOwner) = updateState(AppState.Inactive, VisibilityState.Visible, null)
    override fun onStop(owner: LifecycleOwner) = updateState(AppState.Background, VisibilityState.Hidden, PageTransitionKind.PageHide)

    @Synchronized
    private fun updateState(state: AppState, visibility: VisibilityState, pageKind: PageTransitionKind?) {
        if (closed) return
        if (pageKind != null) onPageTransition(PageTransitionEvent(pageKind, false, 0, 0))
        val c = guards.size
        val next = LifecycleSnapshot(state, visibility, current.persisted, c > 0, c)
        if (next != current) { current = next; onStateChanged(next) }
    }

    @Synchronized
    private fun publishGuardCount() {
        val c = guards.size
        val next = current.copy(hasUnloadGuard = c > 0, activeGuardCount = c)
        if (next != current) { current = next; onStateChanged(next) }
    }

    override fun capabilities(surfaceToken: Long) = LifecycleCapabilities(true, true, false, true, false, 0, 0, 0)
    override fun state(surfaceToken: Long) = current

    override fun registerUnloadGuard(surfaceToken: Long, reason: String): Long {
        val id = nextGuardId.getAndIncrement()
        guards[id] = reason
        publishGuardCount()
        return id
    }

    override fun unregisterUnloadGuard(surfaceToken: Long, guardId: Long): Boolean {
        val removed = guards.remove(guardId) != null
        if (removed) publishGuardCount()
        return removed
    }

    override fun scheduleBackgroundTask(surfaceToken: Long, request: BackgroundTaskRequest): Boolean {
        val wm = WorkManager.getInstance(appContext)
        val constraints = Constraints.Builder()
            .setRequiredNetworkType(if (request.requiresNetwork) NetworkType.CONNECTED else NetworkType.NOT_REQUIRED)
            .setRequiresCharging(request.requiresCharging)
            .build()
        val input = Data.Builder()
            .putString(KEY_TASK_ID, request.taskId)
            .putInt(KEY_TASK_KIND, if (request.kind == BackgroundTaskKind.Processing) 2 else 1)
            .build()
        if (request.periodicIntervalSecs > 0) {
            val interval = request.periodicIntervalSecs.toLong().coerceAtLeast(900L)
            val req = PeriodicWorkRequestBuilder<LifecycleBackgroundWorker>(interval, TimeUnit.SECONDS)
                .setConstraints(constraints).setInputData(input).addTag(WORK_TAG)
                .apply { if (request.earliestBeginDelaySecs > 0) setInitialDelay(request.earliestBeginDelaySecs.toLong(), TimeUnit.SECONDS) }
                .build()
            wm.enqueueUniquePeriodicWork(request.taskId, ExistingPeriodicWorkPolicy.UPDATE, req)
        } else {
            val req = OneTimeWorkRequestBuilder<LifecycleBackgroundWorker>()
                .setConstraints(constraints).setInputData(input).addTag(WORK_TAG)
                .apply { if (request.earliestBeginDelaySecs > 0) setInitialDelay(request.earliestBeginDelaySecs.toLong(), TimeUnit.SECONDS) }
                .build()
            wm.enqueueUniqueWork(request.taskId, ExistingWorkPolicy.REPLACE, req)
        }
        return true
    }

    override fun cancelBackgroundTask(surfaceToken: Long, taskId: String): Boolean {
        WorkManager.getInstance(appContext).cancelUniqueWork(taskId)
        return true
    }

    override fun cancelAllBackgroundTasks(surfaceToken: Long) {
        WorkManager.getInstance(appContext).cancelAllWorkByTag(WORK_TAG)
    }

    override fun completeBackgroundTask(surfaceToken: Long, executionId: Long, outcome: BackgroundTaskOutcome) {
        val completer = activeCompletions.remove(executionId) ?: return
        completer.set(
            when (outcome) {
                BackgroundTaskOutcome.Completed -> ListenableWorker.Result.success()
                BackgroundTaskOutcome.Retry -> ListenableWorker.Result.retry()
                BackgroundTaskOutcome.Expired, BackgroundTaskOutcome.Failed -> ListenableWorker.Result.failure()
            },
        )
    }

    internal fun beginWorkerExecution(taskId: String, kind: BackgroundTaskKind, completer: Completer<ListenableWorker.Result>): Long {
        val id = nextExecId.getAndIncrement()
        activeCompletions[id] = completer
        onBackgroundTask(BackgroundTaskEvent(taskId, id, kind, false))
        return id
    }

    internal fun expireWorkerExecution(executionId: Long, taskId: String, kind: BackgroundTaskKind) {
        val completer = activeCompletions.remove(executionId) ?: return
        onBackgroundTask(BackgroundTaskEvent(taskId, executionId, kind, true))
        completer.set(ListenableWorker.Result.retry())
    }

    @Synchronized
    override fun close() {
        if (closed) return
        closed = true
        mainHandler.post { ProcessLifecycleOwner.get().lifecycle.removeObserver(this) }
        if (activeHost === this) activeHost = null
        activeCompletions.values.forEach { it.set(ListenableWorker.Result.retry()) }
        activeCompletions.clear()
    }
}
