package dev.nve.compose

import android.content.Intent
import dev.nve.android.NveBitmapCache
import android.content.res.Configuration
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicText
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import java.util.concurrent.Executor

/**
 * Reusable Compose host Activity: shows one NVE runtime surface for the bundled
 * `libnve_app.so`, an explicit app library ([EXTRA_APP_PATH], hot-reload builds), or a paired
 * `nve pair` server ([EXTRA_PAIR_CONNECT] / [EXTRA_PAIR_TOKEN]).
 */
open class NveHostActivity : ComponentActivity() {
    private var controller: NveSurfaceController? = null
    private var directHosts: NveAndroidDirectHosts.ActivityLease? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        window.setSoftInputMode(
            WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING or
                WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN,
        )
        val metrics = resources.displayMetrics
        val density = if (metrics.density > 0f) metrics.density else 1f
        val main = Handler(Looper.getMainLooper())
        val host = NativeRuntimeHost(1, metrics.widthPixels / density, metrics.heightPixels / density, density, Executor { main.post(it) })
        directHosts = NveAndroidDirectHosts.acquireForActivity(this, resolveLaunchIntent(intent, savedInstanceState))
        val c = NveSurfaceController(host)
        controller = c
        c.start(
            sourceOf(
                appPath = intent.getStringExtra(EXTRA_APP_PATH),
                pairUri = intent.getStringExtra(EXTRA_PAIR_CONNECT),
                pairToken = intent.getStringExtra(EXTRA_PAIR_TOKEN),
                bundledApp = applicationInfo.nativeLibraryDir + "/libnve_app.so",
            ),
        )
        setContent {
            Box(Modifier.fillMaxSize()) {
                NveSurface(c, Modifier.fillMaxSize())
                c.error?.let { BasicText(it, Modifier.padding(20.dp), style = TextStyle(color = Color.White)) }
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(KEY_LAUNCH_URL_CONSUMED, true)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        directHosts?.onNewIntent(intent)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        directHosts?.onConfigurationChanged(newConfig)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        NveBitmapCache.shared().onTrimMemory(level)
    }

    @Deprecated("Deprecated in Android API 34")
    override fun onLowMemory() {
        super.onLowMemory()
        NveBitmapCache.shared().onLowMemory()
    }

    override fun onDestroy() {
        // Destroy the runtime surface FIRST so all `HostOpsKeepAlive` leases drop to 0 before
        // `directHosts?.close()` unregisters host ops (preventing `unregister_and_wait` deadlock).
        controller?.close()
        controller = null
        directHosts?.close()
        directHosts = null
        super.onDestroy()
    }

    companion object {
        const val EXTRA_APP_PATH = "nve_app_path"
        const val EXTRA_PAIR_CONNECT = "pair_connect"
        const val EXTRA_PAIR_TOKEN = "pair_token"
        const val KEY_LAUNCH_URL_CONSUMED = "nve_launch_url_consumed"

        /**
         * Returns [intent] only for a fresh launch deep link, suppressing replays across Activity
         * recreation (`savedInstanceState` has [KEY_LAUNCH_URL_CONSUMED]) and Recents relaunches
         * ([Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY]).
         */
        internal fun resolveLaunchIntent(intent: Intent?, savedInstanceState: Bundle?): Intent? {
            if (intent == null) return null
            val consumed = savedInstanceState?.getBoolean(KEY_LAUNCH_URL_CONSUMED, false) == true
            val fromHistory = (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0
            return if (!consumed && !fromHistory) intent else null
        }

        /** Pairing wins over an explicit app path, which wins over the bundled app. */
        fun sourceOf(appPath: String?, pairUri: String?, pairToken: String?, bundledApp: String): NveSource {
            val uri = pairUri?.trim().orEmpty()
            if (uri.isNotEmpty()) return NveSource.Paired(uri, pairToken?.trim().orEmpty())
            val path = appPath?.trim().orEmpty()
            return NveSource.App(path.ifEmpty { bundledApp })
        }
    }
}
