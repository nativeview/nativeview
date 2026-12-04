// Header-only Windows `PaintComponent` + `NativeViewComponent` contracts (portable: zero Win32
// or Direct2D header includes).
#pragma once

#include <nve/host/component_registry.hpp>

#include <cstddef>
#include <cstdint>
#include <string_view>

struct ID2D1RenderTarget;
struct ID2D1DeviceContext;
struct ID2D1Factory;
struct ID2D1SolidColorBrush;

namespace nve::win {

class NveWinHost;
class NveWinVisualTree;

/// Direct2D paint context handed to `WinPaintComponent::paint(...)` in DFS z-order.
struct WinPaintContext {
  ID2D1RenderTarget* rt = nullptr;
  ID2D1DeviceContext* dc = nullptr;
  ID2D1Factory* factory = nullptr;
  ID2D1SolidColorBrush* brush = nullptr;
};

using WinPaintComponent = host::PaintComponent<WinPaintContext>;

/// Native view handle and sync context for Windows `NativeViewComponent` plugins.
struct WinNativeViewHandle {
  void* hwnd = nullptr;
};

/// Portable UIA/assistive action forwarded generically to the `WinNativeViewComponent` owning a node.
struct WinNativeA11yAction {
  uint32_t kind = 0u;
  double numeric_value = 0.0;
  size_t anchor_char = 0u;
  size_t focus_char = 0u;
  std::string_view text;
};

struct WinNativeSyncContext {
  void* parent_hwnd = nullptr;
  NveWinHost* host = nullptr;
  float scale = 1.0f;
  void (*on_tab)(void* user, bool reverse) = nullptr;
  void* tab_user = nullptr;
};

/// Optional portable mixin implemented by `WinNativeViewComponent` plugins that manage Win32 child
/// HWNDs needing parent-window message forwarding (`WM_COMMAND` / `WM_CTLCOLOR*`), post-sync
/// placement, or assistive-technology actions (`NveWinHostWindow` queries via `dynamic_cast`).
struct WinNativeChildHook {
  virtual ~WinNativeChildHook() = default;
  virtual void sync_native_children(WinNativeSyncContext& ctx, const NveWinVisualTree& tree) = 0;
  virtual void detach_native_children() noexcept = 0;
  virtual bool handle_parent_message(WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                                     intptr_t lparam, intptr_t* out_result) {
    (void)ctx;
    (void)msg;
    (void)wparam;
    (void)lparam;
    (void)out_result;
    return false;
  }
  virtual bool handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                  const WinNativeA11yAction& action) {
    (void)ctx;
    (void)node_id;
    (void)action;
    return false;
  }
};

using WinNativeViewComponent = host::NativeViewComponent<WinNativeViewHandle, WinNativeSyncContext>;
using WinComponentRegistry = host::ComponentRegistry<WinPaintContext, WinNativeViewHandle, WinNativeSyncContext>;

}  // namespace nve::win
