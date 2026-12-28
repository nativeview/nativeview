// Header-only Windows `PaintComponent` + `NativeViewComponent` contracts (portable: zero Win32
// or Direct2D header includes).
#pragma once

#include <nv/host/component_registry.hpp>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string_view>

struct ID2D1RenderTarget;
struct ID2D1DeviceContext;
struct ID2D1Factory;
struct ID2D1SolidColorBrush;

namespace nv::win {

class DirectWriteTextMeasurer;
class NvWinHost;
class NvWinVisualTree;

/// UI Automation / assistive-technology action kinds shared by `NvWinHostWindow` and plugins.
enum class WinA11yActionKind : uint32_t {
  Unknown = 0, Click = 1, Focus = 2, Blur = 3,
  SetValue = 4, SetNumericValue = 5, ReplaceSelectedText = 6, SetTextSelection = 7,
  ScrollIntoView = 8, ScrollBy = 9, SetScrollOffset = 10,
  Increment = 11, Decrement = 12, Expand = 13, Collapse = 14, ShowContextMenu = 15,
};

/// Direct2D paint context handed to `WinPaintComponent::paint(...)` in DFS z-order.
struct WinPaintContext {
  ID2D1RenderTarget* rt = nullptr;  // where to draw (the frame's target, or a filter recording)
  ID2D1DeviceContext* dc = nullptr;
  ID2D1Factory* factory = nullptr;
  ID2D1SolidColorBrush* brush = nullptr;
  const DirectWriteTextMeasurer* text = nullptr;
  bool native_overlay_active = false;
  /// The frame's render target. Inside a `filter` / `backdrop_filter` recording `rt` is a
  /// recording context on the same device, which changes between frames: create and key cached
  /// device resources (bitmaps) on `resource_target()` so they survive, and draw them on `rt`.
  ID2D1RenderTarget* resource_rt = nullptr;
  [[nodiscard]] ID2D1RenderTarget* resource_target() const noexcept { return resource_rt != nullptr ? resource_rt : rt; }
};

using WinPaintComponent = host::PaintComponent<WinPaintContext>;

/// Native view handle and sync context for Windows `NativeViewComponent` plugins.
struct WinNativeViewHandle {
  void* hwnd = nullptr;
  friend constexpr bool operator==(WinNativeViewHandle, WinNativeViewHandle) noexcept = default;
};

/// Portable UIA/assistive action forwarded generically to the `WinNativeViewComponent` owning a node.
struct WinNativeA11yAction {
  WinA11yActionKind kind = WinA11yActionKind::Unknown;
  double numeric_value = 0.0;
  size_t anchor_char = 0u;
  size_t focus_char = 0u;
  std::string_view text;
};

struct WinNativeSyncContext {
  void* parent_hwnd = nullptr;
  NvWinHost* host = nullptr;
  float scale = 1.0f;
  void (*on_tab)(void* user, bool reverse) = nullptr;
  bool (*on_focus)(void* user, uint32_t node_id) = nullptr;
  void* window_user = nullptr;
};

/// Optional portable mixin implemented by `WinNativeViewComponent` plugins that manage Win32 child
/// HWNDs needing parent-window message forwarding (`WM_COMMAND` / `WM_CTLCOLOR*`), post-sync
/// placement, or assistive-technology actions (`NvWinHostWindow` queries via `dynamic_cast`).
struct WinNativeChildHook {
  virtual ~WinNativeChildHook() = default;
  virtual void sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) = 0;
  virtual void detach_native_children() noexcept = 0;
  virtual bool handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
    return false;
  }
  virtual bool handle_a11y_action(WinNativeSyncContext&, uint32_t, const WinNativeA11yAction&) { return false; }
};

using WinNativeViewComponent = host::NativeViewComponent<WinNativeViewHandle, WinNativeSyncContext>;
using WinComponentRegistry = host::ComponentRegistry<WinPaintContext, WinNativeViewHandle, WinNativeSyncContext>;

/// Combined `WinPaintComponent` + `WinNativeViewComponent` bundle registered via `register_component`.
struct WinComponentBundle {
  std::unique_ptr<WinPaintComponent> paint;
  std::unique_ptr<WinNativeViewComponent> native;
};

/// Registers both paint and native halves of `bundle` on `owner` (`NvWinHost` or `NvWinVisualTree`).
template <typename Owner>
inline bool register_win_component_bundle(Owner& owner, WinComponentBundle bundle) {
  const bool p = bundle.paint && owner.register_paint_component(std::move(bundle.paint));
  return (bundle.native && owner.register_native_view_component(std::move(bundle.native))) || p;
}

}  // namespace nv::win
