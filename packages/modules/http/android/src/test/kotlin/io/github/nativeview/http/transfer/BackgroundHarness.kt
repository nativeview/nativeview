package io.github.nativeview.http.transfer

import android.util.Log
import androidx.work.WorkManager
import androidx.work.testing.SynchronousExecutor
import androidx.work.testing.TestDriver
import androidx.work.testing.WorkManagerTestInitHelper
import io.github.nativeview.http.Fixture
import io.github.nativeview.http.PlatformEngine
import io.github.nativeview.http.Recorder
import io.github.nativeview.http.Session
import io.github.nativeview.http.payload
import io.github.nativeview.hybrid.BackgroundTransferOptions
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpTransferMode
import okhttp3.mockwebserver.MockResponse
import okio.Buffer
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.util.UUID
import java.util.concurrent.TimeUnit

/** An engine with a background session, a `WorkManager` the test drives, and processes that restart. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
abstract class BackgroundHarness {
    @get:Rule
    internal val fixture = Fixture()
    internal val content = payload(400_000)
    internal val dest get() = File(fixture.file("downloads").apply { mkdirs() }, "background.bin")
    internal val config = Session.standardConfig.copy(backgroundSessionId = "sync", userAgent = "Kept/1")
    internal lateinit var driver: TestDriver
    internal lateinit var work: WorkManager
    internal lateinit var engine: PlatformEngine
    internal lateinit var events: Recorder
    internal var session = 0L

    @Before
    fun startWorkManager() {
        val configuration = androidx.work.Configuration.Builder()
            .setMinimumLoggingLevel(Log.ERROR).setExecutor(SynchronousExecutor()).build()
        WorkManagerTestInitHelper.initializeTestWorkManager(fixture.context, configuration)
        driver = checkNotNull(WorkManagerTestInitHelper.getTestDriver(fixture.context))
        work = WorkManager.getInstance(fixture.context)
        engine = fixture.engine
        events = fixture.events
        PlatformEngine.replace(engine)
        session = engine.createSession(config)
        fixture.route = { r ->
            val offset = r.getHeader("Range")?.removePrefix("bytes=")?.removeSuffix("-")?.toInt() ?: 0
            MockResponse().setHeader("ETag", "\"v\"").setBody(Buffer().write(content, offset, content.size - offset)).apply {
                if (offset > 0) setResponseCode(206).setHeader("Content-Range", "bytes $offset-${content.size - 1}/${content.size}")
                if ("slow" in r.path!!) throttleBody(20_000, 20, TimeUnit.MILLISECONDS)
                if ("crawl" in r.path!!) throttleBody(20_000, 130, TimeUnit.MILLISECONDS)
            }
        }
    }

    @After
    fun forgetEngine() = PlatformEngine.replace(null)

    /** A new process: nothing survives but files and scheduled work. */
    internal fun restart(claim: Boolean = true) {
        engine = PlatformEngine(fixture.context)
        PlatformEngine.replace(engine)
        events = fixture.closeLater(Recorder(engine))
        if (claim) session = engine.createSession(config)
    }

    internal fun options(edit: BackgroundTransferOptions.() -> BackgroundTransferOptions = { this }) =
        HttpTransferMode.Background(BackgroundTransferOptions().edit())

    internal fun download(
        path: String = "/",
        mode: HttpTransferMode = options(),
        edit: DownloadRequest.() -> DownloadRequest = { this },
    ) = engine.startDownload(session, DownloadRequest(url = fixture.url(path), destPath = dest.path, mode = mode).edit())

    internal fun scheduled() = work.getWorkInfosByTag(Background.TAG).get()

    internal fun admit(id: UUID = scheduled().single { !it.state.isFinished }.id) = driver.setAllConstraintsMet(id)

    internal val journal get() = File(fixture.context.noBackupFilesDir, "nativeview-http/transfers")

    internal fun keys() = journal.list().orEmpty().filter { it.endsWith(".request") }.map { it.removeSuffix(".request") }

    internal fun transfer(id: String) = keys().firstNotNullOf { key -> engine.transfers.byKey(key)?.takeIf { it.id == id } }

    internal fun infoOf(id: String) = engine.listTransfers(session).single { it.transferId == id }
}
