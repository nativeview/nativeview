package io.github.nativeview.http

import android.content.Context
import io.github.nativeview.hybrid.BackgroundTransferOptions
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpClient
import io.github.nativeview.hybrid.HttpNetworkConstraints
import io.github.nativeview.hybrid.HttpProxyConfig
import io.github.nativeview.hybrid.HttpRedirectPolicy
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpSchemePolicy
import io.github.nativeview.hybrid.HttpSessionConfig
import io.github.nativeview.hybrid.HttpTlsConfig
import io.github.nativeview.hybrid.HttpTlsVersion
import io.github.nativeview.hybrid.HttpTransferMode
import io.github.nativeview.hybrid.HttpTransferState
import io.github.nativeview.hybrid.TransferInfo
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

// The module guide shows these regions, so they compile and run here.

// #region platform-engine
suspend fun loadProfile(context: Context, url: String): String {
    val http = HttpClient(PlatformEngine.get(context))
    val response = http.send(HttpRequest(url = url, followRedirects = true))
    return response.body.decodeToString()
}
// #endregion platform-engine

// #region background-download
class MapDownloads(context: Context) {
    private val http = HttpClient(PlatformEngine.get(context))
    private val session = http.createSession(
        HttpSessionConfig(
            schemePolicy = HttpSchemePolicy.HttpAndHttps,
            tls = HttpTlsConfig(minVersion = HttpTlsVersion.Tls12, maxVersion = HttpTlsVersion.Tls13),
            proxy = HttpProxyConfig.System,
            redirectPolicy = HttpRedirectPolicy.Follow(maxHops = 5),
            constraints = HttpNetworkConstraints(
                allowsCellular = true,
                allowsExpensive = true,
                allowsConstrained = true,
            ),
            // The same id gives the transfers back after the app restarts.
            backgroundSessionId = "maps",
        ),
    )

    fun start(url: String, file: File): String = http.startDownload(
        session,
        DownloadRequest(
            url = url,
            destPath = file.path,
            mode = HttpTransferMode.Background(
                BackgroundTransferOptions(requiresUnmetered = true, notificationTitle = "Offline map"),
            ),
        ),
    )

    /** Call on launch: returns what finished while the app was not running. */
    fun collectFinished(): List<TransferInfo> {
        val finished = http.listTransfers(session).filter { it.state == HttpTransferState.Completed }
        http.ackBackgroundSession("maps")
        return finished
    }
}
// #endregion background-download

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class GuideExampleTest {
    @get:Rule
    internal val fixture = Fixture()

    @Test
    fun theGuideWorks() {
        androidx.work.testing.WorkManagerTestInitHelper.initializeTestWorkManager(fixture.context)
        PlatformEngine.replace(fixture.engine)
        try {
            assertEquals("ok", runBlocking { loadProfile(fixture.context, fixture.url()) })
            val downloads = MapDownloads(fixture.context)
            val id = downloads.start(fixture.url(), fixture.file("map"))
            assertTrue(downloads.collectFinished().isEmpty())
            val work = androidx.work.WorkManager.getInstance(fixture.context).getWorkInfosByTag("nativeview-http:maps").get().single()
            androidx.work.testing.WorkManagerTestInitHelper.getTestDriver(fixture.context)!!.setAllConstraintsMet(work.id)
            fixture.events.awaitState(id, HttpTransferState.Completed)
            assertEquals(listOf(id), downloads.collectFinished().map { it.transferId })
            assertTrue(downloads.collectFinished().isEmpty())
        } finally {
            PlatformEngine.replace(null)
        }
    }
}
