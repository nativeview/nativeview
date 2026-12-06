// Windows toolkit adapter of `nv::native_component::Component`: custom events through
// `NvWinHost::dispatch_custom`, a `STATIC` placeholder child window, `OutputDebugString`
// diagnostics, and `WinNativeChildHook` placement of every view on its node frame.
#include <nv/native_component/windows/native_component.hpp>

#include "NvWinHost.hpp"

#if defined(_WIN32)
#include <windows.h>
#endif

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <string>

namespace nv::native_component_windows {
namespace {

using nv::win::NvWinHost;
using nv::win::NvWinVisualTree;
using nv::win::WinNativeChildHook;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;

#if defined(_WIN32)
std::wstring widen(std::string_view utf8) {
  if (utf8.empty()) return {};
  const int n = ::MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()), nullptr, 0);
  std::wstring out(static_cast<size_t>(n > 0 ? n : 0), L'\0');
  if (n > 0) ::MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()), out.data(), n);
  return out;
}
#endif

struct WinToolkit {
  using Host = NvWinHost*;
  using Parent = void*;
  static Host host(WinNativeSyncContext& ctx) noexcept { return ctx.host; }
  static Parent parent(WinNativeSyncContext& ctx) noexcept { return ctx.parent_hwnd; }
  static bool send_event(Host host, uint32_t node_id, std::string_view name, std::span<const uint8_t> data) {
    return host != nullptr && host->dispatch_custom(node_id, name, data);
  }
  static WinNativeViewHandle make_placeholder(WinNativeSyncContext& ctx, std::string_view label) {
#if defined(_WIN32)
    if (ctx.parent_hwnd == nullptr) return {};
    const std::wstring text = widen(label);
    HWND hwnd = ::CreateWindowExW(0, L"STATIC", text.c_str(), WS_CHILD | WS_BORDER | SS_CENTER | SS_CENTERIMAGE, 0,
                                  0, 0, 0, static_cast<HWND>(ctx.parent_hwnd), nullptr, ::GetModuleHandleW(nullptr),
                                  nullptr);
    return {hwnd};
#else
    (void)ctx;
    (void)label;
    return {};
#endif
  }
  static void unmounted(WinNativeViewHandle view) noexcept {
#if defined(_WIN32)
    if (view.hwnd != nullptr) ::DestroyWindow(static_cast<HWND>(view.hwnd));
#else
    (void)view;
#endif
  }
  static void warn(std::string_view message) noexcept {
#if defined(_WIN32)
    const std::string line = std::string(message) + "\n";
    ::OutputDebugStringA(line.c_str());
#endif
    std::fprintf(stderr, "%.*s\n", static_cast<int>(message.size()), message.data());
  }
};

using Base = nv::native_component::Component<WinNativeViewHandle, WinNativeSyncContext, WinToolkit>;

/// Places every live child window on its node frame (DIPs × `ctx.scale`), shown only while visible.
class WinNativeComponent final : public Base, public WinNativeChildHook {
 public:
  using Base::Base;

  void sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) override {
#if defined(_WIN32)
    const float scale = (std::isfinite(ctx.scale) && ctx.scale > 0.0f) ? ctx.scale : 1.0f;
    const auto px = [scale](float v) { return static_cast<int>(std::lround(v * scale)); };
    for_each_view([&](uint32_t node_id, WinNativeViewHandle view) {
      const auto hwnd = static_cast<HWND>(view.hwnd);
      if (hwnd == nullptr) return;
      if (ctx.parent_hwnd != nullptr && ::GetParent(hwnd) != static_cast<HWND>(ctx.parent_hwnd)) {
        ::SetParent(hwnd, static_cast<HWND>(ctx.parent_hwnd));
      }
      const auto frame = tree.frame_of(node_id);
      const bool visible = frame && frame->visible && frame->opacity > 0.0f;
      if (!frame) {
        ::ShowWindow(hwnd, SW_HIDE);
        return;
      }
      const auto& r = frame->rect;
      ::SetWindowPos(hwnd, nullptr, px(r.x), px(r.y), std::max(0, px(r.right()) - px(r.x)),
                     std::max(0, px(r.bottom()) - px(r.y)),
                     SWP_NOZORDER | SWP_NOACTIVATE | (visible ? SWP_SHOWWINDOW : SWP_HIDEWINDOW));
    });
#else
    (void)ctx;
    (void)tree;
#endif
  }

  void detach_native_children() noexcept override {}
};

}  // namespace

std::unique_ptr<nv::win::WinNativeViewComponent> make_native_component() {
  return std::make_unique<WinNativeComponent>(registry());
}

}  // namespace nv::native_component_windows
