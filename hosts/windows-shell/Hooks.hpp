// Thin Windows shell hook wiring connecting `nativeview-accessibility-windows` (UIA), `WinAppSceneHost`,
// and `WinDesktopMenuHost` onto the module-free `packages/backends/windows` (`NvWinHostWindow`).
#pragma once

#if defined(_WIN32)

#include <nv/windows/host_window.hpp>

#include <nv/accessibility/windows/a11y.h>
#include <nv/app_scene/windows/host.hpp>
#include <nv/app_scene/windows/input_pane.h>
#include <nv/desktop_menu/windows/host.hpp>
#include <nv/app_scene/windows/shell_core.h>

#include <memory>
#include <utility>

namespace nv::win {

namespace detail {

inline int nv_win_scene_resource_lookup(void* ctx, uint32_t resource_id, uint64_t expected_kind,
                                         const uint8_t** out_ptr, size_t* out_len) {
  if (ctx == nullptr || out_ptr == nullptr || out_len == nullptr || resource_id == 0u) return 0;
  const auto* guard = static_cast<const nv::host::RuntimeSceneGuard*>(ctx);
  const auto res = guard->resource(resource_id);
  if (!res || res->kind.value != expected_kind) return 0;
  *out_ptr = res->bytes.data();
  *out_len = res->bytes.size();
  return 1;
}

inline int nv_win_scene_native_semantics_lookup(void* ctx, uint32_t node_id, uint8_t* out_disabled,
                                                uint8_t* out_busy, int16_t* out_default_role,
                                                int8_t* out_focusable) {
  return nv::win::lookup_native_semantics(static_cast<const NvWinVisualTree*>(ctx), node_id,
                                          out_disabled, out_busy, out_default_role, out_focusable);
}

inline WinA11yActionKind map_a11y_action_kind(uint32_t raw_kind) noexcept {
  switch (raw_kind) {
    case NV_A11Y_WIN_ACTION_CLICK: return WinA11yActionKind::Click;
    case NV_A11Y_WIN_ACTION_FOCUS: return WinA11yActionKind::Focus;
    case NV_A11Y_WIN_ACTION_BLUR: return WinA11yActionKind::Blur;
    case NV_A11Y_WIN_ACTION_SET_VALUE: return WinA11yActionKind::SetValue;
    case NV_A11Y_WIN_ACTION_SET_NUMERIC_VALUE: return WinA11yActionKind::SetNumericValue;
    case NV_A11Y_WIN_ACTION_REPLACE_SELECTED_TEXT: return WinA11yActionKind::ReplaceSelectedText;
    case NV_A11Y_WIN_ACTION_SET_TEXT_SELECTION: return WinA11yActionKind::SetTextSelection;
    case NV_A11Y_WIN_ACTION_SCROLL_INTO_VIEW: return WinA11yActionKind::ScrollIntoView;
    case NV_A11Y_WIN_ACTION_SCROLL_BY: return WinA11yActionKind::ScrollBy;
    case NV_A11Y_WIN_ACTION_SET_SCROLL_OFFSET: return WinA11yActionKind::SetScrollOffset;
    case NV_A11Y_WIN_ACTION_INCREMENT: return WinA11yActionKind::Increment;
    case NV_A11Y_WIN_ACTION_DECREMENT: return WinA11yActionKind::Decrement;
    case NV_A11Y_WIN_ACTION_EXPAND: return WinA11yActionKind::Expand;
    case NV_A11Y_WIN_ACTION_COLLAPSE: return WinA11yActionKind::Collapse;
    case NV_A11Y_WIN_ACTION_SHOW_CONTEXT_MENU: return WinA11yActionKind::ShowContextMenu;
    default: return WinA11yActionKind::Unknown;
  }
}

class AccessKitWinA11yProvider final : public WinA11yProvider {
 public:
  AccessKitWinA11yProvider(HWND hwnd, bool is_focused, WinA11yActionSink sink)
      : sink_(std::move(sink)) {
    handle_ = nv_a11y_win_create(hwnd, is_focused ? 1 : 0, &action_cb, this);
  }
  ~AccessKitWinA11yProvider() override {
    if (handle_ != nullptr) { nv_a11y_win_destroy(handle_); handle_ = nullptr; }
  }
  AccessKitWinA11yProvider(const AccessKitWinA11yProvider&) = delete;
  AccessKitWinA11yProvider& operator=(const AccessKitWinA11yProvider&) = delete;
  [[nodiscard]] bool valid() const noexcept { return handle_ != nullptr; }
  bool is_active() const noexcept override { return handle_ != nullptr && nv_a11y_win_is_active(handle_) != 0; }
  void activate() noexcept override { if (handle_ != nullptr) nv_a11y_win_activate(handle_); }
  bool wants_wm_getobject(LPARAM lparam) const noexcept override {
    return handle_ != nullptr && nv_a11y_win_wants_wm_getobject(static_cast<intptr_t>(lparam)) != 0;
  }
  bool handle_wm_getobject(WPARAM wparam, LPARAM lparam, LRESULT* out_result) noexcept override {
    if (handle_ == nullptr || out_result == nullptr) return false;
    intptr_t res = 0;
    if (nv_a11y_win_handle_wm_getobject(handle_, static_cast<uintptr_t>(wparam), static_cast<intptr_t>(lparam), &res) != 0) {
      *out_result = static_cast<LRESULT>(res);
      return true;
    }
    return false;
  }
  void set_window_focus(bool focused) noexcept override { if (handle_ != nullptr) nv_a11y_win_set_window_focus(handle_, focused ? 1 : 0); }
  void sync_scene(const host::RuntimeSceneGuard& guard, const NvWinVisualTree* visual_tree,
                  uint32_t focused_node_id, float scale_factor,
                  const char* window_title_utf8) noexcept override {
    if (handle_ == nullptr || !nv_a11y_win_is_active(handle_)) return;
    (void)nv_a11y_win_sync_scene(handle_, &guard.raw(), &nv_win_scene_resource_lookup,
                                  const_cast<host::RuntimeSceneGuard*>(&guard),
                                  &nv_win_scene_native_semantics_lookup,
                                  const_cast<NvWinVisualTree*>(visual_tree), focused_node_id,
                                  scale_factor, window_title_utf8);
  }
  bool is_action_epoch_live(uint32_t se, uint32_t st) const noexcept override { return handle_ != nullptr && nv_a11y_win_is_action_epoch_live(handle_, se, st) != 0; }

 private:
  static void action_cb(void* ctx, const NvA11yWinAction* raw) {
    if (ctx == nullptr || raw == nullptr) return;
    auto* self = static_cast<AccessKitWinA11yProvider*>(ctx);
    if (!self->sink_) return;
    WinA11yAction act{};
    act.node_id = raw->node_id;
    act.scene_epoch = raw->scene_epoch; act.store_epoch = raw->store_epoch;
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
  NvA11yWinHandle* handle_ = nullptr;
};

class WinInputPaneGuard final : public WinOwnedGuard {
 public:
  WinInputPaneGuard(HWND hwnd, std::function<void(WinKeyboardInsetEvent)> on_insets) {
    auto* state = new std::function<void(WinKeyboardInsetEvent)>(std::move(on_insets));
    pane_ = nv_as_win_input_pane_create(hwnd, &callback, state, &release_state);
  }
  ~WinInputPaneGuard() override {
    if (pane_ != nullptr) { nv_as_win_input_pane_destroy(pane_); pane_ = nullptr; }
  }
  WinInputPaneGuard(const WinInputPaneGuard&) = delete;
  WinInputPaneGuard& operator=(const WinInputPaneGuard&) = delete;
  [[nodiscard]] bool valid() const noexcept { return pane_ != nullptr; }

 private:
  static void callback(void* ctx, NvKeyboardInsets raw) {
    if (ctx == nullptr) return;
    auto* fn = static_cast<std::function<void(WinKeyboardInsetEvent)>*>(ctx);
    if (*fn) (*fn)(WinKeyboardInsetEvent{raw.height, raw.animation_duration_ms, raw.flags});
  }
  static void release_state(void* ctx) {
    delete static_cast<std::function<void(WinKeyboardInsetEvent)>*>(ctx);
  }
  NvAsWinInputPane* pane_ = nullptr;
};

}  // namespace detail

/// Builds the full Win32 shell hooks wiring `app-scene` flyout/tool-window styles, multi-monitor
/// coordinate conversion, and `nativeview-accessibility-windows` UIA onto `NvWinHostWindow`.
[[nodiscard]] inline WinWindowHooks make_win_shell_window_hooks() {
  return WinWindowHooks{
      .apply_window_style = [](HWND hwnd, const WinHostWindowOptions& opts) {
        if (opts.borderless_flyout) {
          (void)nv::app_scene::WinAppSceneHost::apply_flyout_style(
              hwnd, static_cast<nv::hybrid::SurfaceMaterial>(opts.material),
              opts.always_on_top || opts.borderless_flyout, true);
        } else if (opts.tool_window) {
          (void)nv::app_scene::WinAppSceneHost::apply_tool_window_style(hwnd, opts.always_on_top);
        }
      },
      .logical_rect_to_physical = &nv_as_win_logical_rect_to_physical,
      .create_a11y_provider = [](HWND hwnd, bool focused, WinA11yActionSink sink)
          -> std::unique_ptr<WinA11yProvider> {
        auto p = std::make_unique<detail::AccessKitWinA11yProvider>(hwnd, focused, std::move(sink));
        return p->valid() ? std::move(p) : nullptr;
      },
      .attach_input_pane = [](HWND hwnd, std::function<void(WinKeyboardInsetEvent)> on_insets)
          -> std::unique_ptr<WinOwnedGuard> {
        auto g = std::make_unique<detail::WinInputPaneGuard>(hwnd, std::move(on_insets));
        return g->valid() ? std::move(g) : nullptr;
      },
  };
}

/// Attaches a non-owning `WinDesktopMenuHost` to `win` via `set_message_hook`, `set_on_hwnd_ready`,
/// and `set_on_hwnd_teardown` (safe pre-`create()`, post-`create()`, and on re-attach).
inline void attach_win_desktop_menu(NvWinHostWindow& win,
                                    nv::desktop_menu::WinDesktopMenuHost& menu) {
  const uint32_t tb_msg = nv::desktop_menu::WinDesktopMenuHost::taskbar_created_message();
  // Invoke any prior teardown before installing the new binding so re-attaching never leaks.
  win.set_on_hwnd_teardown([&menu](uint32_t sid) { menu.unbind_window_hwnd(sid); });
  win.set_message_hook([&menu, tb_msg](uint32_t sid, HWND hwnd, UINT msg, WPARAM wparam,
                                       LPARAM lparam, LRESULT* out_result) -> bool {
    const bool is_menu_msg =
        msg == WM_COMMAND || msg == nv::desktop_menu::kWmNvShowContextMenu ||
        msg == nv::desktop_menu::kWmNvTrayCallback || msg == nv::desktop_menu::kWmNvMenuInvoke;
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
    nv::desktop_menu::WinDesktopMenuHost& menu) {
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

}  // namespace nv::win

#endif  // defined(_WIN32)
