/* Win32 touch keyboard (`IInputPaneInterop` -> `InputPane` `Showing`/`Hiding`) observer and
 * portable `OccludedRect` -> `NV_EVENT_WINDOW_KEYBOARD_INSETS` mapper shared by both the D2D
 * (`packages/backends/windows`) and Skia (`packages/backends/skia-desktop`) Win32 hosts.
 */
#ifndef NV_APP_SCENE_WINDOWS_INPUT_PANE_H
#define NV_APP_SCENE_WINDOWS_INPUT_PANE_H

#include <nv/generated/nv_abi.generated.h>

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** Client-relative rectangle in logical DIPs (matching WinRT `InputPane.OccludedRect`). */
typedef struct NvWinInputPaneRect {
  float x;
  float y;
  float width;
  float height;
} NvWinInputPaneRect;

/**
 * Maps a WinRT `InputPane.OccludedRect` (client-relative DIPs) against client `(width, height)`
 * DIPs into canonical generated `NvKeyboardInsets`. Only bottom-docked bands covering at least
 * 90% of client width (`KEYBOARD_DOCK_MIN_WIDTH_RATIO`) report visible occlusion; floating/split
 * touch keyboards yield hidden `{0, 0, 0}`. `NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE` is always 0.
 */
NvKeyboardInsets nv_as_win_input_pane_occluded_to_insets(
    NvWinInputPaneRect occluded_dips,
    float client_width_dips,
    float client_height_dips);

/** Encodes `insets` into the canonical 8-byte little-endian `NV_EVENT_WINDOW_KEYBOARD_INSETS` payload. */
void nv_as_win_encode_keyboard_insets(NvKeyboardInsets insets, uint8_t out_le[8]);

typedef void (*NvAsWinInputPaneCallback)(void* ctx, NvKeyboardInsets insets);
/** Optional destructor invoked once the last in-flight callback & observer reference drops to 0. */
typedef void (*NvAsWinInputPaneReleaseCtx)(void* ctx);
typedef struct NvAsWinInputPane NvAsWinInputPane;

/**
 * Attaches an `IInputPaneInterop::GetForWindow(hwnd)` observer listening to both `Showing` and
 * `Hiding` on the HWND owner thread. Takes ownership of `ctx` via `release_ctx` (invoked even on
 * attachment failure if non-null) so in-flight callbacks can never use-after-free on teardown.
 * Returns `NULL` on non-Windows, when `hwnd` is null, or when WinRT `InputPane` is unavailable.
 */
NvAsWinInputPane* nv_as_win_input_pane_create(
    void* hwnd,
    NvAsWinInputPaneCallback cb,
    void* ctx,
    NvAsWinInputPaneReleaseCtx release_ctx);

/** Revokes future callbacks, unregisters `Showing`/`Hiding`, and destroys `pane` (null-safe). */
void nv_as_win_input_pane_destroy(NvAsWinInputPane* pane);

#ifdef __cplusplus
}
#endif

#endif /* NV_APP_SCENE_WINDOWS_INPUT_PANE_H */
