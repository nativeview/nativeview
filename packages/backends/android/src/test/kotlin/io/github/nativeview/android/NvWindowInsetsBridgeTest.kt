package io.github.nativeview.android

import io.github.nativeview.android.internal.*
import android.graphics.Insets as AndroidInsets
import android.view.DisplayCutout
import android.view.WindowInsets
import android.view.WindowManager
import io.github.nativeview.host.generated.NvAbi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** `NvWindowInsetsBridge` safe-area / occlusion encoding (Robolectric). */
class NvWindowInsetsBridgeTest : RendererTestBase() {
    @Test
    fun windowInsetsBridgeEncodesDeduplicatesAndClampsLocalOcclusion() {
        assertTrue(NvWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE))
        assertFalse(NvWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING))
        assertFalse(NvWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_PAN))

        // Partial embedded view ending 100px above screen bottom under a 300px IME -> 200px local overlap.
        assertEquals(200f, NvWindowInsetsBridge.clampLocalBottomOcclusionPx(900, 1000, 300), 0.01f)
        assertEquals(0f, NvWindowInsetsBridge.clampLocalBottomOcclusionPx(600, 1000, 300), 0.01f)

        val pushes = ArrayList<Triple<Int, Int, ByteArray>>()
        val bridge = NvWindowInsetsBridge(root, 2f, false) { svc, ev, bytes ->
            pushes.add(Triple(svc, ev, bytes.copyOf()))
        }
        val shown = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 96, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.of(0, 0, 0, 640))
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        bridge.applyInsetsApi30(root, shown, 250)
        assertEquals(3, pushes.size)

        val safePush = pushes[0]
        assertEquals(NvAbi.SERVICE_WINDOW, safePush.first)
        assertEquals(NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS, safePush.second)
        assertEquals(NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES, safePush.third.size)
        val safeBb = ByteBuffer.wrap(safePush.third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(48f, safeBb.getFloat(0), 0.01f)
        assertEquals(0f, safeBb.getFloat(4), 0.01f)
        assertEquals(34f, safeBb.getFloat(8), 0.01f)
        assertEquals(0f, safeBb.getFloat(12), 0.01f)

        val cutoutPush = pushes[1]
        assertEquals(NvAbi.SERVICE_WINDOW, cutoutPush.first)
        assertEquals(NvAbi.EVENT_WINDOW_DISPLAY_CUTOUT, cutoutPush.second)
        assertEquals(NvAbi.DISPLAY_CUTOUT_HEADER_BYTES, cutoutPush.third.size)
        assertEquals(NvAbi.DISPLAY_CUTOUT_KIND_NONE, cutoutPush.third[16].toInt() and 0xFF)
        assertEquals(0, cutoutPush.third[17].toInt() and 0xFF)

        val kbPush = pushes[2]
        assertEquals(NvAbi.SERVICE_WINDOW, kbPush.first)
        assertEquals(NvAbi.EVENT_WINDOW_KEYBOARD_INSETS, kbPush.second)
        assertEquals(NvAbi.WINDOW_KEYBOARD_INSETS_BYTES, kbPush.third.size)
        val kbBb = ByteBuffer.wrap(kbPush.third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(320f, kbBb.getFloat(0), 0.01f)
        assertEquals(250, kbBb.getShort(4).toInt() and 0xFFFF)
        assertEquals(NvAbi.KEYBOARD_INSET_FLAG_VISIBLE, kbBb.getShort(6).toInt() and 0xFFFF)

        // Identical insets deduplicate cleanly (0 extra pushes).
        bridge.applyInsetsApi30(root, shown, 250)
        assertEquals("deduplicated steady-state insets", 3, pushes.size)

        // Keyboard hide pushes height=0, flags=0 (safe area & cutout unchanged -> deduped).
        val hidden = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 96, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.NONE)
            .setVisible(WindowInsets.Type.ime(), false)
            .build()
        bridge.applyInsetsApi30(root, hidden, 0)
        assertEquals(4, pushes.size)
        val hideBb = ByteBuffer.wrap(pushes[3].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(0f, hideBb.getFloat(0), 0.01f)
        assertEquals(0, hideBb.getShort(6).toInt() and 0xFFFF)

        // During an active IME animation (`onPrepare` -> `onProgress` -> `onEnd`), `applyInsetsApi30`
        // must NOT jump to final IME height on frame 0; only `onProgress` and `onEnd` advance IME.
        bridge.onImeAnimationPrepared()
        bridge.applyInsetsApi30(root, shown, 250)
        assertEquals("imeAnimating suppresses frame-0 IME jump in onApplyWindowInsets", 4, pushes.size)

        val midAnim = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.of(0, 0, 0, 320))
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        bridge.onImeAnimationProgress(root, midAnim)
        assertEquals(5, pushes.size)
        val midBb = ByteBuffer.wrap(pushes[4].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(160f, midBb.getFloat(0), 0.01f)

        bridge.onImeAnimationEnded(shown)
        assertEquals(6, pushes.size)
        val endBb = ByteBuffer.wrap(pushes[5].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(320f, endBb.getFloat(0), 0.01f)

        // Empty-frame keyboard show (`isVisible(IME) == true`, `Insets.NONE`) must transition open
        // keyboard to hidden (`height == 0`, `VISIBLE` bit cleared — RN #59559).
        val emptyShow = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 96, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.NONE)
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        bridge.applyInsetsApi30(root, emptyShow, 200)
        assertEquals(7, pushes.size)
        val emptyShowBb = ByteBuffer.wrap(pushes[6].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(0f, emptyShowBb.getFloat(0), 0.01f)
        assertEquals(0, emptyShowBb.getShort(6).toInt() and NvAbi.KEYBOARD_INSET_FLAG_VISIBLE)

        // Legacy API 28+ DisplayCutout merge preserves notch safe-area insets and publishes cutout.
        val legacyPushes = ArrayList<Triple<Int, Int, ByteArray>>()
        val legacyBridge = NvWindowInsetsBridge(root, 2f, false) { svc, ev, bytes ->
            legacyPushes.add(Triple(svc, ev, bytes.copyOf()))
        }
        val cutout = DisplayCutout(AndroidInsets.of(0, 120, 0, 0), null, null, null, null)
        @Suppress("DEPRECATION")
        val legacyInsets = WindowInsets.Builder()
            .setSystemWindowInsets(AndroidInsets.of(0, 48, 0, 60))
            .setDisplayCutout(cutout)
            .build()
        legacyBridge.applySafeAreaLegacy(legacyInsets)
        assertEquals(2, legacyPushes.size)
        val legacyBb = ByteBuffer.wrap(legacyPushes[0].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals("DisplayCutout top (120px / 2 = 60dp) merges over 48px system bar", 60f, legacyBb.getFloat(0), 0.01f)
        assertEquals(30f, legacyBb.getFloat(8), 0.01f)
        assertEquals(NvAbi.EVENT_WINDOW_DISPLAY_CUTOUT, legacyPushes[1].second)
        val legacyCutoutBb = ByteBuffer.wrap(legacyPushes[1].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(60f, legacyCutoutBb.getFloat(0), 0.01f)
    }
}
