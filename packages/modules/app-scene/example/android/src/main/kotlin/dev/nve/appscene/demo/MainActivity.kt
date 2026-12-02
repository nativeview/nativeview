package dev.nve.appscene.demo

import android.content.Intent
import android.os.Bundle
import dev.nve.appscene.AndroidAppSceneHost
import dev.nve.compose.NveHostActivity

/**
 * Android Compose Activity hosting `libnve_app_scene_demo.so` via [NveHostActivity] and
 * [AndroidAppSceneHost] (multi-window adjacent secondary launches routed by
 * `EXTRA_NVE_SURFACE_KEY`, Picture-in-Picture, and native bottom-sheet modals).
 */
class MainActivity : NveHostActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        if (intent.getStringExtra(EXTRA_APP_PATH).isNullOrBlank()) {
            intent.putExtra(
                EXTRA_APP_PATH,
                applicationInfo.nativeLibraryDir + "/libnve_app_scene_demo.so",
            )
        }
        applySurfaceIntentMetadata(intent)
        super.onCreate(savedInstanceState)
        applySurfaceKeyProp(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        applySurfaceIntentMetadata(intent)
        applySurfaceKeyProp(intent)
    }

    private fun applySurfaceIntentMetadata(source: Intent) {
        val surfaceTitle = source.getStringExtra(AndroidAppSceneHost.EXTRA_NVE_SURFACE_TITLE)
        if (!surfaceTitle.isNullOrBlank()) {
            title = surfaceTitle
        }
    }

    private fun applySurfaceKeyProp(source: Intent) {
        val surfaceKey = source.getStringExtra(AndroidAppSceneHost.EXTRA_NVE_SURFACE_KEY)?.trim()
        if (!surfaceKey.isNullOrEmpty()) {
            controller?.setProps { w ->
                val mark = w.beginMap(1)
                w.writeMapKey("surface_key")
                w.writeStr(surfaceKey)
                w.end(mark)
            }
        }
    }
}
