#ifndef NV_A11Y_WIN_H
#define NV_A11Y_WIN_H

#include <stddef.h>
#include <stdint.h>

#include <nv/accessibility/windows/nv_a11y_win_action_abi.generated.h>

#ifdef __cplusplus
extern "C" {
#endif

struct NvSceneView;
typedef struct NvA11yWinHandle NvA11yWinHandle;

/* Invoked while the internal callback-teardown lock is held (and potentially from a COM MTA worker
 * thread on Windows). Implementations MUST copy `text_ptr[0..text_len]` and enqueue/post to the UI
 * thread; they MUST NOT synchronously call back into any `nv_a11y_win_*` function or destroy the
 * owning window/handle. */
typedef void (*NvA11yWinActionCallback)(void* ctx, const NvA11yWinAction* action);

/* Borrows resource bytes from the caller's live scene guard for the duration of `sync_scene`. */
typedef int (*NvA11yResourceLookupFn)(void* ctx,
                                       uint32_t resource_id,
                                       uint64_t expected_kind,
                                       const uint8_t** out_ptr,
                                       size_t* out_len);

/* Borrows optional plugin-supplied native semantics (`WinNativeSemantics`) for `node_id` during
 * `sync_scene`. Returns 1 when `node_id` carries native semantics and populates:
 *   - `out_disabled`: 1 if effectively disabled by the native component, else 0.
 *   - `out_busy`: 1 if busy/loading, else 0.
 *   - `out_default_role`: fallback `NV_ARIA_ROLE_*` (>= 0) when `nv.accessibility` omits a role,
 *     or -1 when no fallback role applies.
 *   - `out_focusable`: 1 if focusable, 0 if explicitly non-focusable, -1 if unspecified.
 * Returns 0 when the node has no native semantics override. */
typedef int (*NvA11yWinNativeSemanticsLookupFn)(void* ctx,
                                                 uint32_t node_id,
                                                 uint8_t* out_disabled,
                                                 uint8_t* out_busy,
                                                 int16_t* out_default_role,
                                                 int8_t* out_focusable);

/* Must be called right after `CreateWindowExW` (never inside `WM_GETOBJECT`). */
NvA11yWinHandle* nv_a11y_win_create(void* hwnd,
                                      int is_window_focused,
                                      NvA11yWinActionCallback on_action,
                                      void* action_ctx);

/* Detaches the action callback atomically before freeing the UIA adapter; safe on NULL. */
void nv_a11y_win_destroy(NvA11yWinHandle* handle);

/* Returns 1 if `lparam` targets the client/UIA root and should be routed through this adapter. */
int nv_a11y_win_wants_wm_getobject(intptr_t lparam);

/* Returns 1 once an assistive technology has requested the tree (or `activate` was called). */
int nv_a11y_win_is_active(const NvA11yWinHandle* handle);

/* Marks the bridge active so the next `sync_scene` mirrors the scene ahead of `handle_wm_getobject`. */
void nv_a11y_win_activate(NvA11yWinHandle* handle);

/* Mirrors `scene` when active and pushes any incremental UIA update. Returns 1 if an update fired.
 * Preconditions (guaranteed by `nativeview-runtime`): `scene->scroll_offsets` is sorted ascending by
 * `node_id` and `scene->dirty_resources` is sorted ascending by resource id. */
int nv_a11y_win_sync_scene(NvA11yWinHandle* handle,
                            const struct NvSceneView* scene,
                            NvA11yResourceLookupFn res_lookup,
                            void* res_ctx,
                            NvA11yWinNativeSemanticsLookupFn sem_lookup,
                            void* sem_ctx,
                            uint32_t focused_node_id,
                            float scale_factor,
                            const char* window_title_utf8);

/* Updates top-level HWND focus state (call from `WM_SETFOCUS` / `WM_KILLFOCUS`). */
void nv_a11y_win_set_window_focus(NvA11yWinHandle* handle, int is_focused);

/* Handles `WM_GETOBJECT`. Returns 1 and writes `*out_lresult` when handled, 0 for `DefWindowProc`. */
int nv_a11y_win_handle_wm_getobject(NvA11yWinHandle* handle,
                                     uintptr_t wparam,
                                     intptr_t lparam,
                                     intptr_t* out_lresult);

/* Returns 1 iff `(scene_epoch, store_epoch)` stamped on a queued `NvA11yWinAction` still matches
 * the live mirrored scene on `handle`, or 0 if the scene was replaced/unsynced or `handle` is NULL.
 * Lock-free and safe to call before each item in a drained action batch. */
int nv_a11y_win_is_action_epoch_live(const NvA11yWinHandle* handle,
                                     uint32_t scene_epoch,
                                     uint32_t store_epoch);

#ifdef __cplusplus
}
#endif

#endif /* NV_A11Y_WIN_H */
