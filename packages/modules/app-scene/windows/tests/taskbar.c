/* A taskbar call can pump an STA message that closes the owner before it returns.
 * The final Clear and Release must both run after the callback unwinds. */
#include "../internal.h"
#include <shobjidl.h>
#include <stdlib.h>

static NvAsWinCore* owner;
static unsigned inside, clears, releases, values;

static ULONG STDMETHODCALLTYPE released(ITaskbarList3* self) {
  (void)self;
  if (inside || clears != 1u || releases != 0u) abort();
  ++releases;
  return 0;
}

static HRESULT STDMETHODCALLTYPE state(ITaskbarList3* self, HWND window, TBPFLAG mode) {
  (void)self;
  if (inside || releases || !IsWindow(window)) abort();
  if (mode == TBPF_NOPROGRESS) ++clears;
  return S_OK;
}

static HRESULT STDMETHODCALLTYPE value(ITaskbarList3* self, HWND window, ULONGLONG n, ULONGLONG total) {
  (void)self;
  if (n != 42 || total != 100 || values++) abort();
  inside = 1u;
  nv_as_win_core_destroy(owner);
  if (releases || clears || !IsWindow(window)) abort();
  inside = 0u;
  return S_OK;
}

int main(void) {
  static ITaskbarList3Vtbl methods;
  static ITaskbarList3 taskbar;
  HWND window;
  methods.Release = released;
  methods.SetProgressState = state;
  methods.SetProgressValue = value;
  taskbar.lpVtbl = &methods;
  owner = nv_as_win_core_create();
  if (!owner || !owner->ui_hwnd) abort();
  window = owner->ui_hwnd;
  owner->taskbar = &taskbar;
  nv_as_win_set_owner_hwnd(owner, window);
  nv_as_win_set_progress(owner, 1, 0, 0, 0, 42);
  nv_as_win_flush_progress(owner);
  if (values != 1u || clears != 1u || releases != 1u || IsWindow(window)) abort();
  return 0;
}
