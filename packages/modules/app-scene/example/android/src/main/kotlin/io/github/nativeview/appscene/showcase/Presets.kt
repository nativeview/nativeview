package io.github.nativeview.appscene.showcase

import io.github.nativeview.appscene.AndroidAppSceneHost
import io.github.nativeview.hybrid.DismissPolicy
import io.github.nativeview.hybrid.FlyoutAnchorKind
import io.github.nativeview.hybrid.FlyoutEdge
import io.github.nativeview.hybrid.FlyoutReanchorSpec
import io.github.nativeview.hybrid.NvAppSceneSurfacePolicy
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.Size2f
import io.github.nativeview.hybrid.SurfaceOpenSpec
import io.github.nativeview.hybrid.SurfaceRole

data class LogEntry(
    val sequence: Int,
    val action: String,
    val detail: String,
    val status: String,
)

data class TrackedSurface(
    val id: Int,
    val key: String,
    val role: SurfaceRole,
    val title: String,
    val bounds: ScreenRect,
    val state: SceneState = SceneState.Normal,
    val closePending: Boolean = false,
    val hibernateOnDismiss: Boolean = false,
)

enum class ValidationProbe(val label: String) {
    EMPTY_KEY("Empty key"),
    OVERSIZED_KEY("Key > cap"),
    CONTROL_CHAR_KEY("Ctrl char key"),
    OVERSIZED_TITLE("Title > cap"),
    NUL_TITLE("NUL title"),
    UNKNOWN_FLAGS("Unknown flags"),
    ZERO_WIDTH_BOUNDS("Zero bounds"),
    NAN_BOUNDS("NaN bounds"),
    MIN_EXCEEDS_MAX("min > max"),
    SHEET_NO_PARENT("Sheet parent=0"),
    FLYOUT_NO_ANCHOR("Flyout anchor=None"),
    OVERSIZED_BADGE("Badge > cap"),
    CONTROL_CHAR_BADGE("Ctrl char badge"),
    OVERSIZED_PROPS("Props > cap"),
    ZERO_ID_FOCUS("Focus id=0"),
    ZERO_ID_TITLE("Title id=0"),
    INVALID_SET_BOUNDS("Invalid bounds"),
    REANCHOR_NONE("Reanchor None");

    fun invoke(host: AndroidAppSceneHost, surfaceToken: Long) {
        when (this) {
            EMPTY_KEY -> host.openSurface(surfaceToken, ShowcasePresets.primarySpec(key = ""))
            OVERSIZED_KEY -> host.openSurface(
                surfaceToken,
                ShowcasePresets.primarySpec(key = "k".repeat(NvAppSceneSurfacePolicy.MAX_SURFACE_KEY_BYTES + 1)),
            )
            CONTROL_CHAR_KEY -> host.openSurface(
                surfaceToken,
                ShowcasePresets.primarySpec(key = "bad\u0007key"),
            )
            OVERSIZED_TITLE -> host.openSurface(
                surfaceToken,
                ShowcasePresets.primarySpec(
                    key = "probe-title",
                    title = "t".repeat(NvAppSceneSurfacePolicy.MAX_WINDOW_TITLE_BYTES + 1),
                ),
            )
            NUL_TITLE -> host.openSurface(
                surfaceToken,
                ShowcasePresets.primarySpec(key = "probe-nul", title = "a\u0000b"),
            )
            UNKNOWN_FLAGS -> host.openSurface(
                surfaceToken,
                ShowcasePresets.primarySpec(key = "probe-flags").copy(flags = 1 shl 16),
            )
            ZERO_WIDTH_BOUNDS -> host.openSurface(
                surfaceToken,
                ShowcasePresets.primarySpec(key = "probe-zero").copy(initialBounds = ScreenRect(0f, 0f, 0f, 200f)),
            )
            NAN_BOUNDS -> host.openSurface(
                surfaceToken,
                ShowcasePresets.primarySpec(key = "probe-nan").copy(initialBounds = ScreenRect(Float.NaN, 0f, 200f, 200f)),
            )
            MIN_EXCEEDS_MAX -> host.openSurface(
                surfaceToken,
                ShowcasePresets.primarySpec(key = "probe-minmax").copy(
                    minSize = Size2f(500f, 400f),
                    maxSize = Size2f(300f, 300f),
                ),
            )
            SHEET_NO_PARENT -> host.openSurface(
                surfaceToken,
                ShowcasePresets.sheetSpec(parentSurfaceId = 0, key = "probe-sheet"),
            )
            FLYOUT_NO_ANCHOR -> host.openSurface(
                surfaceToken,
                SurfaceOpenSpec(
                    surfaceKey = "probe-flyout",
                    role = SurfaceRole.AnchoredFlyout,
                    title = "Flyout",
                    initialBounds = ScreenRect(0f, 0f, 240f, 180f),
                    anchorKind = FlyoutAnchorKind.None,
                ),
            )
            OVERSIZED_BADGE -> host.setAppBadge(
                surfaceToken,
                "9".repeat(NvAppSceneSurfacePolicy.MAX_APP_BADGE_BYTES + 1),
            )
            CONTROL_CHAR_BADGE -> host.setAppBadge(surfaceToken, "1\u0007")
            OVERSIZED_PROPS -> host.openSurface(
                surfaceToken,
                ShowcasePresets.primarySpec(key = "probe-props").copy(
                    initialProps = ByteArray(NvAppSceneSurfacePolicy.MAX_INITIAL_PROPS_BYTES + 1),
                ),
            )
            ZERO_ID_FOCUS -> host.focusSurface(surfaceToken, 0)
            ZERO_ID_TITLE -> host.setSurfaceTitle(surfaceToken, 0, "Title")
            INVALID_SET_BOUNDS -> host.setSurfaceBounds(surfaceToken, 1, ScreenRect(0f, 0f, 0f, 100f))
            REANCHOR_NONE -> host.reanchorFlyout(
                surfaceToken,
                FlyoutReanchorSpec(
                    surfaceId = 1,
                    anchorKind = FlyoutAnchorKind.None,
                    anchorId = 0,
                    anchorRect = null,
                    preferredEdge = FlyoutEdge.Auto,
                ),
            )
        }
    }
}

object ShowcasePresets {
    fun primarySpec(key: String = "main", title: String = "AppScene Primary"): SurfaceOpenSpec =
        SurfaceOpenSpec(
            surfaceKey = key,
            singleton = true,
            role = SurfaceRole.Primary,
            title = title,
            initialBounds = ScreenRect(0f, 0f, 412f, 915f),
            flags = 0x3,
        )

    fun secondarySpec(key: String = "settings", title: String = "AppScene Settings"): SurfaceOpenSpec =
        SurfaceOpenSpec(
            surfaceKey = key,
            singleton = true,
            role = SurfaceRole.Secondary,
            title = title,
            initialBounds = ScreenRect(48f, 48f, 420f, 360f),
            flags = 0x3,
        )

    fun sheetSpec(
        parentSurfaceId: Int,
        key: String = "sheet",
        hibernateOnDismiss: Boolean = false,
    ): SurfaceOpenSpec = SurfaceOpenSpec(
        surfaceKey = key,
        singleton = true,
        role = SurfaceRole.Sheet,
        title = "Modal Bottom Sheet",
        initialBounds = ScreenRect(0f, 0f, 360f, 240f),
        flags = 0x10,
        parentSurfaceId = parentSurfaceId,
        dismiss = DismissPolicy.Transient,
        hibernateOnDismiss = hibernateOnDismiss,
    )

    fun pipSpec(key: String = "pip"): SurfaceOpenSpec = SurfaceOpenSpec(
        surfaceKey = key,
        singleton = true,
        role = SurfaceRole.PictureInPicture,
        title = "Live PiP Monitor",
        initialBounds = ScreenRect(0f, 0f, 320f, 180f),
        flags = 0x8,
    )
}
