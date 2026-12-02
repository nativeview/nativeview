// `NveWinHostWindow` Win32 message dispatch (`WNDPROC`).
#include "NveWinHostWindow.hpp"
#include "NveWinHostWindowInternal.hpp"

#include <nve_a11y_win.h>
#include <nve/host/utf16.hpp>

#include <windowsx.h>

#include <cwchar>
#include <string>

namespace nve::win {

using host_window_internal::ScopedFlag;

LRESULT CALLBACK NveWinHostWindow::static_wnd_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  NveWinHostWindow* self = nullptr;
  if (msg == WM_NCCREATE) {
    self = static_cast<NveWinHostWindow*>(reinterpret_cast<const CREATESTRUCTW*>(lparam)->lpCreateParams);
    ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
    self->hwnd_ = hwnd;
    self->wake_hwnd_.store(hwnd, std::memory_order_release);
  } else {
    self = reinterpret_cast<NveWinHostWindow*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
  }
  return self != nullptr ? self->handle_message(hwnd, msg, wparam, lparam) : ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

LRESULT NveWinHostWindow::handle_message(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  if (host_ == nullptr) return ::DefWindowProcW(hwnd, msg, wparam, lparam);  // WM_NCCREATE .. create()'s end
  switch (msg) {
    case WM_ERASEBKGND: return 1;
    case WM_PAINT: on_paint(); return 0;
    case WM_SIZE:
      if (!in_dpi_change_) sync_surface_size();
      return 0;
    case WM_DPICHANGED: {
      const UINT new_dpi = static_cast<UINT>(HIWORD(wparam));
      const float new_scale = new_dpi > 0u ? static_cast<float>(new_dpi) / 96.0f : dpi_scale();
      active_scale_ = new_scale;
      {
        const ScopedFlag dpi_guard(in_dpi_change_);
        if (const auto* suggested = reinterpret_cast<const RECT*>(lparam); suggested != nullptr) {
          const int sw = static_cast<int>(suggested->right - suggested->left);
          const int sh = static_cast<int>(suggested->bottom - suggested->top);
          if (sw > 0 && sh > 0) {
            ::SetWindowPos(hwnd_, nullptr, suggested->left, suggested->top, sw, sh, SWP_NOZORDER | SWP_NOACTIVATE);
          }
        }
        sync_surface_size(new_scale);  // (WM_SIZE may not fire when the pixel size is unchanged)
      }
      if (on_dpi_changed_) on_dpi_changed_(static_cast<uint32_t>(new_dpi));
      return 0;
    }
    case WM_SETTINGCHANGE: {
      if (on_setting_change_) {
        std::string param_utf8;
        if (lparam != 0) {
          const auto* raw = reinterpret_cast<LPCWSTR>(lparam);
          const size_t len = std::wcslen(raw);
          if (const auto u8 = host::utf16_to_utf8(
                  std::u16string_view(reinterpret_cast<const char16_t*>(raw), len));
              u8.has_value()) {
            param_utf8 = *u8;
          }
        }
        on_setting_change_(param_utf8);
      }
      return 0;
    }
    case WM_APP_WAKE: (void)host_->pump(); return 0;
    case WM_APP_SYNC_INPUTS:
      input_sync_posted_ = false;
      inputs_.sync(effective_dpi_scale());
      return 0;
    case WM_APP_A11Y_ACTION: drain_a11y_actions(); return 0;
    case WM_GETOBJECT:
      if (a11y_ != nullptr && nve_a11y_win_wants_wm_getobject(static_cast<intptr_t>(lparam))) {
        if (!nve_a11y_win_is_active(a11y_)) {
          nve_a11y_win_activate(a11y_);
          sync_a11y_now();
        }
        intptr_t res = 0;
        if (nve_a11y_win_handle_wm_getobject(a11y_, static_cast<uintptr_t>(wparam), static_cast<intptr_t>(lparam),
                                             &res)) {
          return static_cast<LRESULT>(res);
        }
      }
      break;
    case WM_SETFOCUS:
    case WM_EXITMENULOOP:
    case WM_EXITSIZEMOVE:
      if (a11y_ != nullptr) nve_a11y_win_set_window_focus(a11y_, 1);
      break;
    case WM_KILLFOCUS:
      // Moving focus to a child native `EDIT` control keeps focus inside this top-level window.
      if (wparam != 0 && ::IsChild(hwnd_, reinterpret_cast<HWND>(wparam))) break;
      if (a11y_ != nullptr) nve_a11y_win_set_window_focus(a11y_, 0);
      break;
    case WM_ENTERMENULOOP:
    case WM_ENTERSIZEMOVE:
      if (a11y_ != nullptr) nve_a11y_win_set_window_focus(a11y_, 0);
      break;
    case WM_KEYDOWN:
    case WM_SYSKEYDOWN: on_key(wparam, lparam, true); return 0;
    case WM_KEYUP:
    case WM_SYSKEYUP: on_key(wparam, lparam, false); return 0;
    case WM_LBUTTONDOWN: {
      const auto alive = alive_;
      const float x = dip(GET_X_LPARAM(lparam)), y = dip(GET_Y_LPARAM(lparam));
      ::SetFocus(hwnd_);    // clicking the surface blurs a focused text input (may destroy `this`)
      if (!alive->load(std::memory_order_acquire)) return 0;
      ::SetCapture(hwnd_);  // the release arrives here even outside the window
      const uint32_t focus_id = host_->focus_target(x, y);
      const bool focus_changed = host_->set_focused_node(focus_id);
      if (!alive->load(std::memory_order_acquire)) return 0;
      if (focus_changed) sync_a11y_now();
      (void)host_->pointer_down(x, y);
      return 0;
    }
    case WM_LBUTTONUP: {
      const auto alive = alive_;
      ::ReleaseCapture();
      const PressResult r = host_->pointer_up(dip(GET_X_LPARAM(lparam)), dip(GET_Y_LPARAM(lparam)));
      if (!alive->load(std::memory_order_acquire)) return 0;
      if (!r.href.empty()) open_link(r.href);
      return 0;
    }
    case WM_MOUSEWHEEL: on_wheel(wparam, lparam, false); return 0;
    case WM_MOUSEHWHEEL: on_wheel(wparam, lparam, true); return 0;
    case WM_MOUSEMOVE:
      if (!tracking_leave_) {
        TRACKMOUSEEVENT tme{sizeof(TRACKMOUSEEVENT), TME_LEAVE, hwnd_, 0};
        tracking_leave_ = ::TrackMouseEvent(&tme) != FALSE;
      }
      host_->pointer_move(dip(GET_X_LPARAM(lparam)), dip(GET_Y_LPARAM(lparam)));
      return 0;
    case WM_MOUSELEAVE:
      tracking_leave_ = false;
      host_->pointer_leave();
      return 0;
    case WM_SETCURSOR:
      if (reinterpret_cast<HWND>(wparam) == hwnd_ && LOWORD(lparam) == HTCLIENT) {
        POINT pt{};  // where the cursor is now (not the last WM_MOUSEMOVE)
        if (::GetCursorPos(&pt) && ::ScreenToClient(hwnd_, &pt)) {
          ::SetCursor(::LoadCursorW(nullptr, system_cursor(host_->cursor_at(dip(pt.x), dip(pt.y)))));
          return TRUE;
        }
      }
      break;  // child EDITs and the frame set their own
    case WM_COMMAND:
      if (inputs_.on_command(wparam, lparam)) return 0;
      if (desktop_menu_host_ != nullptr &&
          desktop_menu_host_->handle_window_message(options_.surface_id, hwnd, msg, wparam, lparam)) {
        return 0;
      }
      break;
    case nve::desktop_menu::kWmNveShowContextMenu:
    case nve::desktop_menu::kWmNveTrayCallback:
    case nve::desktop_menu::kWmNveMenuInvoke:
      if (desktop_menu_host_ != nullptr &&
          desktop_menu_host_->handle_window_message(options_.surface_id, hwnd, msg, wparam, lparam)) {
        return 0;
      }
      break;
    case WM_CTLCOLOREDIT:
    case WM_CTLCOLORSTATIC:  // read-only / disabled EDITs
      if (HBRUSH brush = inputs_.on_ctl_color(reinterpret_cast<HDC>(wparam), reinterpret_cast<HWND>(lparam))) {
        return reinterpret_cast<LRESULT>(brush);
      }
      break;
    case WM_ACTIVATE:
      if (LOWORD(wparam) == WA_INACTIVE && on_deactivate_) {
        const auto alive = alive_;
        const auto cb = on_deactivate_;
        const uint32_t sid = options_.surface_id;
        cb(sid);
        if (!alive->load(std::memory_order_acquire)) return 0;
      }
      break;
    case WM_CLOSE: {
      const auto alive = alive_;
      const auto cb = on_close_request_;
      const uint32_t sid = options_.surface_id;
      const bool allow = !cb || cb(sid);
      if (!alive->load(std::memory_order_acquire)) return 0;
      if (allow && hwnd_ != nullptr && ::IsWindow(hwnd_)) {
        ::DestroyWindow(hwnd_);
      }
      return 0;
    }
    case WM_DESTROY: {
      alive_->store(false, std::memory_order_release);
      wake_hwnd_.store(nullptr, std::memory_order_release);  // later wakes are dropped
      host_->set_on_change({});      // no repaint / overlay resync from here on
      host_->set_on_scene_sync({});  // no UIA sync during teardown
      revoke_drop_target();          // revoke OLE IDropTarget before destroying HWND
      destroy_a11y();                // detach UIA action callbacks before destroying HWND
      if (desktop_menu_host_ != nullptr) {
        desktop_menu_host_->unbind_window_hwnd(options_.surface_id);
        desktop_menu_host_ = nullptr;
      }
      inputs_.detach();              // destroying EDITs raises EN_KILLFOCUS: ignored once detached
      discard_render_target();
      hwnd_ = nullptr;
      // `on_destroy` may delete `this` (window manager): detach it from the HWND first so the
      // trailing WM_NCDESTROY never reaches a dead object, and touch no member afterwards.
      ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
      const auto on_destroy = on_destroy_;
      const bool quit = options_.quit_on_destroy;
      const uint32_t sid = options_.surface_id;
      if (on_destroy) on_destroy(sid);
      if (quit) ::PostQuitMessage(0);
      return 0;
    }
    default:
      if (desktop_menu_host_ != nullptr) {
        const uint32_t tb_msg = nve::desktop_menu::WinDesktopMenuHost::taskbar_created_message();
        if (tb_msg != 0u && msg == tb_msg) {
          (void)desktop_menu_host_->handle_window_message(options_.surface_id, hwnd, msg, wparam,
                                                          lparam);
        }
      }
      break;
  }
  return ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

}  // namespace nve::win
