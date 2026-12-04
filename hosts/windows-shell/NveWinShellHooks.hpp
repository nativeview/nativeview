// Thin Windows shell hook wiring connecting `nve-accessibility-windows` (UIA), `WinAppSceneHost`,
// and `WinDesktopMenuHost` onto the module-free `packages/backends/windows` (`NveWinHostWindow`).
#pragma once

#if defined(_WIN32)

#include "NveWinHostWindow.hpp"

#include <nve_a11y_win.h>
#include <windows/NveAppSceneWin.hpp>
#include <windows/NveDesktopMenuWin.hpp>
#include <windows/nve_app_scene_win_core.h>

#include <memory>
#include <utility>

namespace nve::win {

namespace detail {

inline int nve_win_scene_resource_lookup(void* ctx, uint32_t resource_id, uint64_t expected_kind,
                                         const uint8_t** out_ptr, size_t* out_len) {
  if (ctx == nullptr || out_ptr == nullptr || out_len == nullptr || resource_id == 0u) return 0;
  const auto* guard = static_cast<const nve::host::RuntimeSceneGuard*>(ctx);
  const auto res = guard->resource(resource_id);
  if (!res || res->kind.value != expected_kind) return 0;
  *out_ptr = res->bytes.data();
  *out_len = res->bytes.size();
  return 1;
}

inline WinA11yActionKind map_a11y_action_kind(uint32_t raw_kind) noexcept {
  switch (raw_kind) {
    case NVE_A11Y_WIN_ACTION_CLICK: return WinA11yActionKind::Click;
    case NVE_A11Y_WIN_ACTION_FOCUS: return WinA11yActionKind::Focus;
    case NVE_A11Y_WIN_ACTION_BLUR: return WinA11yActionKind::Blur;
    case NVE_A11Y_WIN_ACTION_SET_VALUE: return WinA11yActionKind::SetValue;
    case NVE_A11Y_WIN_ACTION_SET_NUMERIC_VALUE: return WinA11yActionKind::SetNumericValue;
    case NVE_A11Y_WIN_ACTION_REPLACE_SELECTED_TEXT: return WinA11yActionKind::ReplaceSelectedText;
    case NVE_A11Y_WIN_ACTION_SET_TEXT_SELECTION: return WinA11yActionKind::SetTextSelection;
    case NVE_A11Y_WIN_ACTION_SCROLL_INTO_VIEW: return WinA11yActionKind::ScrollIntoView;
    case NVE_A11Y_WIN_ACTION_SCROLL_BY: return WinA11yActionKind::ScrollBy;
    case NVE_A11Y_WIN_ACTION_SET_SCROLL_OFFSET: return WinA11yActionKind::SetScrollOffset;
    case NVE_A11Y_WIN_ACTION_INCREMENT: return WinA11yActionKind::Increment;
    case NVE_A11Y_WIN_ACTION_DECREMENT: return WinA11yActionKind::Decrement;
    case NVE_A11Y_WIN_ACTION_EXPAND: return WinA11yActionKind::Expand;
    case NVE_A11Y_WIN_ACTION_COLLAPSE: return WinA11yActionKind::Collapse;
    case NVE_A11Y_WIN_ACTION_SHOW_CONTEXT_MENU: return WinA11yActionKind::ShowContextMenu;
    default: return WinA11yActionKind::Unknown;
  }
}

class AccessKitWinA11yProvider final : public WinA11yProvider {
 public:
  AccessKitWinA11yProvider(HWND hwnd, bool is_focused, WinA11yActionSink sink)
      : sink_(std::move(sink)) {
    handle_ = nve_a11y_win_create(hwnd, is_focused ? 1 : 0, &action_cb, this);
  }
  ~AccessKitWinA11yProvider() override {
    if (handle_ != nullptr) { nve_a11y_win_destroy(handle_); handle_ = nullptr; }
  }
  AccessKitWinA11yProvider(const AccessKitWinA11yProvider&) = delete;
  AccessKitWinA11yProvider& operator=(const AccessKitWinA11yProvider&) = delete;
  [[nodiscard]] bool valid() const noexcept { return handle_ != nullptr; }
  bool is_active() const noexcept override { return handle_ != nullptr && nve_a11y_win_is_active(handle_) != 0; }
  void activate() noexcept override { if (handle_ != nullptr) nve_a11y_win_activate(handle_); }
  bool wants_wm_getobject(LPARAM lparam) const noexcept override {
    return handle_ != nullptr && nve_a11y_win_wants_wm_getobject(static_cast<intptr_t>(lparam)) != 0;
  }
  bool handle_wm_getobject(WPARAM wparam, LPARAM lparam, LRESULT* out_result) noexcept override {
    if (handle_ == nullptr || out_result == nullptr) return false;
    intptr_t res = 0;
    if (nve_a11y_win_handle_wm_getobject(handle_, static_cast<uintptr_t>(wparam), static_cast<intptr_t>(lparam), &res) != 0) {
      *out_result = static_cast<LRESULT>(res);
      return true;
    }
    return false;
  }
  void set_window_focus(bool focused) noexcept override { if (handle_ != nullptr) nve_a11y_win_set_window_focus(handle_, focused ? 1 : 0); }
  void sync_scene(const host::RuntimeSceneGuard& guard, uint32_t focused_node_id,
                  float scale_factor, const char* window_title_utf8) noexcept override {
    if (handle_ == nullptr || !nve_a11y_win_is_active(handle_)) return;
    (void)nve_a11y_win_sync_scene(handle_, &guard.raw(), &nve_win_scene_resource_lookup,
                                  const_cast<host::RuntimeSceneGuard*>(&guard), focused_node_id,
                                  scale_factor, window_title_utf8);
  }

 private:
  static void action_cb(void* ctx, const NveA11yWinAction* raw) {
    if (ctx == nullptr || raw == nullptr) return;
    auto* self = static_cast<AccessKitWinA11yProvider*>(ctx);
    if (!self->sink_) return;
    WinA11yAction act{};
    act.node_id = raw->node_id;
    act.kind = map_a11y_action_kind(raw->kind);
    act.x = raw->x;
    act.y = raw->y;
    act.numeric_value = raw->numeric_value;
    act.anchor_char = raw->anchor_char;
    act.focus_char = raw->focus_char;
    if (raw->text_ptr != nullptr && raw->text_len > 0u) {
      act.text.assign(reinterpret_cast<const char*>(raw->text_ptr), raw->text_len);
    }
    self->sink_(std::move(act));
  }

  WinA11yActionSink sink_;
  NveA11yWinHandle* handle_ = nullptr;
};

}  // namespace detail

/// Builds the full Win32 shell hooks wiring `app-scene` flyout/tool-window styles, multi-monitor
/// coordinate conversion, and `nve-accessibility-windows` UIA onto `NveWinHostWindow`.
[[nodiscard]] inline WinWindowHooks make_win_shell_window_hooks() {
  return WinWindowHooks{
      .apply_window_style = [](HWND hwnd, const WinHostWindowOptions& opts) {
        if (opts.borderless_flyout) {
          (void)nve::app_scene::WinAppSceneHost::apply_flyout_style(
              hwnd, static_cast<nve::hybrid::SurfaceMaterial>(opts.material),
              opts.always_on_top || opts.borderless_flyout, true);
        } else if (opts.tool_window) {
          (void)nve::app_scene::WinAppSceneHost::apply_tool_window_style(hwnd, opts.always_on_top);
        }
      },
      .logical_rect_to_physical = &nve_as_win_logical_rect_to_physical,
      .create_a11y_provider = [](HWND hwnd, bool focused, WinA11yActionSink sink)
          -> std::unique_ptr<WinA11yProvider> {
        auto p = std::make_unique<detail::AccessKitWinA11yProvider>(hwnd, focused, std::move(sink));
        return p->valid() ? std::move(p) : nullptr;
      },
  };
}

/// Attaches a non-owning `WinDesktopMenuHost` to `win` via `set_message_hook`, `set_on_hwnd_ready`,
/// and `set_on_hwnd_teardown` (safe pre-`create()`, post-`create()`, and on re-attach).
inline void attach_win_desktop_menu(NveWinHostWindow& win,
                                    nve::desktop_menu::WinDesktopMenuHost& menu) {
  const uint32_t tb_msg = nve::desktop_menu::WinDesktopMenuHost::taskbar_created_message();
  // Invoke any prior teardown before installing the new binding so re-attaching never leaks.
  win.set_on_hwnd_teardown([&menu](uint32_t sid) { menu.unbind_window_hwnd(sid); });
  win.set_message_hook([&menu, tb_msg](uint32_t sid, HWND hwnd, UINT msg, WPARAM wparam,
                                       LPARAM lparam, LRESULT* out_result) -> bool {
    const bool is_menu_msg =
        msg == WM_COMMAND || msg == nve::desktop_menu::kWmNveShowContextMenu ||
        msg == nve::desktop_menu::kWmNveTrayCallback || msg == nve::desktop_menu::kWmNveMenuInvoke;
    if (is_menu_msg) {
      if (menu.handle_window_message(sid, hwnd, msg, wparam, lparam)) {
        if (out_result != nullptr) *out_result = 0;
        return true;
      }
      return false;
    }
    if (tb_msg != 0u && msg == tb_msg) {
      (void)menu.handle_window_message(sid, hwnd, msg, wparam, lparam);
    }
    return false;
  });
  win.set_on_hwnd_ready([&menu](uint32_t sid, HWND hwnd) {
    if (hwnd != nullptr) menu.bind_window_hwnd(sid, hwnd);
  });
}

/// Builds a pre-dispatch Win32 message translator applying `WinDesktopMenuHost` accelerators.
[[nodiscard]] inline WinMessageTranslator make_win_menu_translator(
    nve::desktop_menu::WinDesktopMenuHost& menu) {
  return [&menu](MSG& msg) -> bool {
    if (msg.hwnd == nullptr) return false;
    HWND root_hwnd = ::GetAncestor(msg.hwnd, GA_ROOT);
    if (root_hwnd == nullptr) root_hwnd = msg.hwnd;
    if (HACCEL haccel = menu.accelerator_table_for_hwnd(root_hwnd);
        haccel != nullptr && ::TranslateAcceleratorW(root_hwnd, haccel, &msg) != 0) {
      return true;
    }
    return false;
  };
}

}  // namespace nve::win

#endif  // defined(_WIN32)
