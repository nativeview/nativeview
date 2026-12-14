package io.github.nativeview.compose

import android.content.Intent
import io.github.nativeview.linking.ActivityLinking
import io.github.nativeview.splash.ActivitySplash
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
import io.github.nativeview.haptics.compose.BindComposeHaptics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import java.util.concurrent.Executor

/**
 * Reusable Compose host Activity: shows one NV runtime surface for the bundled
 * `libnv_app.so`, an explicit app library ([EXTRA_APP_PATH], hot-reload builds), or a paired
 * `nv pair` server ([EXTRA_PAIR_CONNECT] / [EXTRA_PAIR_TOKEN]).
 */
open class NvHostActivity : ComponentActivity() {
    protected var controller: NvSurfaceController? = null
    private var directHosts: NvAndroidDirectHosts.ActivityLease? = null
    private var linking: ActivityLinking? = null
    private var splash: ActivitySplash? = null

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
        val services = NvAndroidDirectHosts.acquireForActivity(this)
        directHosts = services
        splash = ActivitySplash.onCreate(this, savedInstanceState)
        // Registers Linking and replays this Activity's deep link (not a pairing intent) into its
        // fresh runtime, targeted at the Activity's own (recreation-stable) surface id.
        val initialPair = pairTargetOf(intent)
        val l = ActivityLinking.onCreate(this, savedInstanceState, if (initialPair == null) intent else null)
        linking = l
        val host = NativeRuntimeHost(l.surfaceId(), metrics.widthPixels / density, metrics.heightPixels / density, density, Executor { main.post(it) })
        val c = NvSurfaceController(host, services.hosts.composeRegistry())
        controller = c
        c.start(
            initialPair ?: sourceOf(
                appPath = intent?.getStringExtra(EXTRA_APP_PATH),
                pairUri = null,
                pairToken = null,
                bundledApp = applicationInfo.nativeLibraryDir + "/libnv_app.so",
            ),
        )
        setContent {
            BindComposeHaptics(services.hosts.haptics)
            Box(Modifier.fillMaxSize()) {
                NvSurface(c, Modifier.fillMaxSize())
                c.error?.let { BasicText(it, Modifier.padding(20.dp), style = TextStyle(color = Color.White)) }
            }
        }
        window.decorView.post {
            if (c.error != null) {
                splash?.forceHide()
            } else {
                splash?.notifyFirstFrame()
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        val pair = pairTargetOf(intent)
        if (pair != null) {
            controller?.start(pair)
            return
        }
        linking?.onNewIntent(intent)
    }

    @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (directHosts?.hosts?.share?.onActivityResult(requestCode, resultCode, data) != true) {
            super.onActivityResult(requestCode, resultCode, data)
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        linking?.onSaveInstanceState(outState)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        directHosts?.onConfigurationChanged(newConfig)
    }

    override fun onDestroy() {
        // Release Compose views while their hosts are live, then drop the runtime surface
        // before unregistering the Direct host operations it leases.
        super.onDestroy()
        controller?.close()
        controller = null
        splash?.onDestroy()
        splash = null
        linking?.onDestroy(isChangingConfigurations)
        linking = null
        directHosts?.close()
        directHosts = null
    }

    companion object {
        const val EXTRA_APP_PATH = "nv_app_path"
        const val EXTRA_PAIR_CONNECT = "pair_connect"
        const val EXTRA_PAIR_TOKEN = "pair_token"

        /** Extracts a [NvSource.Paired] target from `pair_connect`/`pair_token` extras or an `nv://pair` URI. */
        fun pairTargetOf(intent: Intent?): NvSource.Paired? {
            if (intent == null) return null
            var uri = intent.getStringExtra(EXTRA_PAIR_CONNECT)?.trim()?.takeIf { it.isNotEmpty() }
            var token = intent.getStringExtra(EXTRA_PAIR_TOKEN)?.trim()?.takeIf { it.isNotEmpty() }
            val data = intent.data
            if (uri == null && data != null &&
                "nv".equals(data.scheme, ignoreCase = true) &&
                "pair".equals(data.host, ignoreCase = true)
            ) {
                uri = data.getQueryParameter("endpoint")?.trim()?.takeIf { it.isNotEmpty() }
                if (uri == null && !data.getQueryParameter("host").isNullOrBlank()) {
                    uri = data.toString().trim().takeIf { it.isNotEmpty() }
                }
                if (token == null) {
                    token = data.getQueryParameter("token")?.trim()?.takeIf { it.isNotEmpty() }
                }
            }
            return uri?.let { NvSource.Paired(it, token.orEmpty()) }
        }

        /** Pairing wins over an explicit app path, which wins over the bundled app. */
        fun sourceOf(appPath: String?, pairUri: String?, pairToken: String?, bundledApp: String): NvSource {
            val uri = pairUri?.trim().orEmpty()
            if (uri.isNotEmpty()) return NvSource.Paired(uri, pairToken?.trim().orEmpty())
            val path = appPath?.trim().orEmpty()
            return NvSource.App(path.ifEmpty { bundledApp })
        }
    }
}
