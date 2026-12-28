// `NvWinHostWindow` Win32 message dispatch (`WNDPROC`).
#include <nv/windows/host_window.hpp>
#include <nv/windows/host_window_internal.hpp>

#include <nv/host/utf16.hpp>
#if defined(_WIN32)
#include <nv/host/win32_display_corners.hpp>
#endif

#include <windowsx.h>

#include <cmath>
#include <cwchar>
#include <string>

namespace nv::win {

using host_window_internal::ScopedFlag;

bool NvWinHost::sync_window_display_corners(HWND hwnd) noexcept {
#if defined(_WIN32)
  const UINT dpi = (hwnd != nullptr && ::IsWindow(hwnd)) ? ::GetDpiForWindow(hwnd) : 0u;
  const float dpi_scale = dpi > 0u ? static_cast<float>(dpi) / 96.0f : config_.scale_factor;
  return set_display_corners(host::query_win32_window_display_corners(hwnd, dpi_scale));
#else
  (void)hwnd;
  return set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u});
#endif
}

LRESULT CALLBACK NvWinHostWindow::static_wnd_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  NvWinHostWindow* self = nullptr;
  if (msg == WM_NCCREATE) {
    self = static_cast<NvWinHostWindow*>(reinterpret_cast<const CREATESTRUCTW*>(lparam)->lpCreateParams);
    ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
    self->hwnd_ = hwnd;
    self->wake_hwnd_.store(hwnd, std::memory_order_release);
  } else {
    self = reinterpret_cast<NvWinHostWindow*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
  }
  return self != nullptr ? self->handle_message(hwnd, msg, wparam, lparam) : ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

LRESULT NvWinHostWindow::handle_message(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  if (host_ == nullptr) return ::DefWindowProcW(hwnd, msg, wparam, lparam);  // WM_NCCREATE .. create()'s end
  switch (msg) {
    case WM_ERASEBKGND: return 1;
    case WM_PAINT: on_paint(); return 0;
    case WM_SIZE:
      if (!in_dpi_change_) sync_surface_size();
      return 0;
    case WM_STYLECHANGED:
      (void)host_->sync_window_display_corners(hwnd_);
      break;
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
      report_gesture_settings();  // drag rectangle / double-click time may have changed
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
    case WM_APP_WAKE: {
      const auto alive = alive_;
      (void)host_->pump();
      if (alive->load(std::memory_order_acquire)) sync_tick_timer();
      return 0;
    }
    case WM_TIMER:
      if (wparam == kTickTimerId) {
        const auto alive = alive_;
        kill_tick_timer();
        (void)host_->pump();
        if (alive->load(std::memory_order_acquire)) sync_tick_timer();
        return 0;
      }
      if (wparam == kLivePaintTimerId) {
        (void)host_->tick_live_paint();
        sync_live_paint_timer();
        return 0;
      }
      if (wparam == kScrollSnapTimerId) {
        kill_scroll_snap_timer();
        (void)host_->settle_pending_scroll_snap();
        return 0;
      }
      if (wparam == kWheelPinchTimerId) {
        kill_wheel_pinch_timer();
        (void)host_->end_wheel_pinch(false, static_cast<uint64_t>(static_cast<uint32_t>(::GetMessageTime())) * 1000ULL);
        return 0;
      }
      break;
    case WM_APP_SYNC_NATIVE_VIEWS:
      native_sync_posted_ = false;
      host_->visual_tree().sync_native_children(effective_dpi_scale());
      return 0;
    case WM_APP_A11Y_ACTION: drain_a11y_actions(); return 0;
    case WM_APP_KEYBOARD_INSETS: {
      WinKeyboardInsetEvent ev{};
      bool has = false;
      {
        std::lock_guard<std::mutex> lock(keyboard_delivery_->mu);
        has = keyboard_delivery_->has_pending;
        ev = keyboard_delivery_->pending;
        keyboard_delivery_->has_pending = false;
      }
      if (has && host_ != nullptr) (void)host_->push_keyboard_insets(ev.height, ev.animation_duration_ms, ev.flags);
      return 0;
    }
    case WM_GETOBJECT:
      if (a11y_ != nullptr && a11y_->wants_wm_getobject(lparam)) {
        if (!a11y_->is_active()) {
          a11y_->activate();
          sync_a11y_now();
        }
        LRESULT res = 0;
        if (a11y_->handle_wm_getobject(wparam, lparam, &res)) {
          return res;
        }
      }
      break;
    case WM_SETFOCUS:
    case WM_EXITMENULOOP:
    case WM_EXITSIZEMOVE:
      if (a11y_ != nullptr) a11y_->set_window_focus(true);
      break;
    case WM_KILLFOCUS:
      // Moving focus to a native child HWND keeps focus inside this top-level window.
      if (wparam != 0 && ::IsChild(hwnd_, reinterpret_cast<HWND>(wparam))) break;
      if (a11y_ != nullptr) a11y_->set_window_focus(false);
      break;
    case WM_ENTERMENULOOP:
    case WM_ENTERSIZEMOVE:
      if (a11y_ != nullptr) a11y_->set_window_focus(false);
      break;
    case WM_KEYDOWN:
    case WM_SYSKEYDOWN: on_key(wparam, lparam, true); return 0;
    case WM_KEYUP:
    case WM_SYSKEYUP: on_key(wparam, lparam, false); return 0;
    case WM_PASTE: if (handle_paste_clipboard(0u)) return 0; break;
    case WM_LBUTTONDOWN:
    case WM_LBUTTONUP:
    case WM_RBUTTONDOWN:
    case WM_RBUTTONUP:
    case WM_MBUTTONDOWN:
    case WM_MBUTTONUP:
    case WM_MOUSEMOVE:
    case WM_MOUSELEAVE: return on_mouse(msg, wparam, lparam);
    case WM_PARENTNOTIFY:
      if (LOWORD(wparam) == WM_LBUTTONDOWN && !host_->visual_tree().top_layer().empty()) {
        const float px = dip(GET_X_LPARAM(lparam));
        const float py = dip(GET_Y_LPARAM(lparam));
        const WinNodeVisual* hit = host_->visual_tree().hit_test(px, py);
        (void)host_->press_top_layer(px, py, hit != nullptr ? hit->id : 0u);
      }
      break;
    case WM_POINTERDOWN:
    case WM_POINTERUPDATE:
    case WM_POINTERUP:
    case WM_POINTERLEAVE:
    case WM_POINTERCAPTURECHANGED:
      if (on_pointer(msg, wparam)) return 0;
      break;  // the mouse: DefWindowProc promotes it to WM_MOUSE*
    case WM_CAPTURECHANGED:
      if (!releasing_capture_) cancel_mouse_pointer();
      return 0;  // unexpected capture loss mid drag / thumb drag
    case WM_MOUSEWHEEL: on_wheel(wparam, lparam, false); return 0;
    case WM_MOUSEHWHEEL: on_wheel(wparam, lparam, true); return 0;
    case WM_SETCURSOR:
      if (reinterpret_cast<HWND>(wparam) == hwnd_ && LOWORD(lparam) == HTCLIENT) {
        POINT pt{};  // where the cursor is now (not the last WM_MOUSEMOVE)
        if (::GetCursorPos(&pt) && ::ScreenToClient(hwnd_, &pt)) {
          ::SetCursor(::LoadCursorW(nullptr, system_cursor(host_->cursor_at(dip(pt.x), dip(pt.y)))));
          return TRUE;
        }
      }
      break;  // native child HWNDs and the frame set their own
    case WM_COMMAND: {
      intptr_t native_res = 0;
      if (host_->visual_tree().handle_parent_message(msg, static_cast<uintptr_t>(wparam),
                                                     static_cast<intptr_t>(lparam), &native_res)) {
        return static_cast<LRESULT>(native_res);
      }
      if (message_hook_) {
        const auto alive = alive_;
        const auto hook = message_hook_;
        const uint32_t sid = options_.surface_id;
        LRESULT hook_res = 0;
        if (hook(sid, hwnd, msg, wparam, lparam, &hook_res)) {
          return hook_res;
        }
        if (!alive->load(std::memory_order_acquire)) return 0;
      }
      break;
    }
    case WM_HSCROLL:
    case WM_VSCROLL:
    case WM_NOTIFY:
    case WM_DRAWITEM:
    case WM_CTLCOLOREDIT:
    case WM_CTLCOLORSTATIC: {
      intptr_t native_res = 0;
      if (host_->visual_tree().handle_parent_message(msg, static_cast<uintptr_t>(wparam),
                                                     static_cast<intptr_t>(lparam), &native_res)) {
        return static_cast<LRESULT>(native_res);
      }
      break;
    }
    case WM_ACTIVATE:
      if (LOWORD(wparam) == WA_INACTIVE) {
        const auto alive = alive_;
        cancel_pointers();
        if (!alive->load(std::memory_order_acquire)) return 0;
      }
      if (LOWORD(wparam) == WA_INACTIVE && on_deactivate_) {
        const auto alive = alive_;
        const auto cb = on_deactivate_;
        const uint32_t sid = options_.surface_id;
        cb(sid);
        if (!alive->load(std::memory_order_acquire)) return 0;
      }
      break;
    case WM_COMPACTING:
      notify_memory_pressure(NV_MEMORY_PRESSURE_CRITICAL);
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
      host_->set_on_post_sync({});
      {
        std::lock_guard<std::mutex> lock(keyboard_delivery_->mu);
        keyboard_delivery_->revoked = true;
        keyboard_delivery_->wake_hwnd = nullptr;
      }
      revoke_drop_target();          // revoke OLE IDropTarget before destroying HWND
      input_pane_guard_.reset();     // detach IInputPane handlers before destroying HWND
      (void)::RemovePropW(hwnd_, L"MicrosoftTabletPenServiceProperty");
      destroy_a11y();                // detach UIA action callbacks before destroying HWND
      message_hook_ = {};
      on_hwnd_ready_ = {};
      if (auto teardown = std::exchange(on_hwnd_teardown_, {}); teardown) {
        teardown(options_.surface_id);
      }
      if (live_paint_interval_ms_) {
        ::KillTimer(hwnd, kLivePaintTimerId);
        live_paint_interval_ms_ = 0u;
      }
      if (tick_timer_active_) {
        ::KillTimer(hwnd, kTickTimerId);
        tick_timer_active_ = false;
      }
      if (scroll_snap_timer_active_) {
        ::KillTimer(hwnd, kScrollSnapTimerId);
        scroll_snap_timer_active_ = false;
      }
      kill_wheel_pinch_timer();
      host_->visual_tree().detach_native_children();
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
      if (msg >= WM_USER && message_hook_) {
        const auto alive = alive_;
        const auto hook = message_hook_;
        const uint32_t sid = options_.surface_id;
        LRESULT hook_res = 0;
        if (hook(sid, hwnd, msg, wparam, lparam, &hook_res)) {
          return hook_res;
        }
        if (!alive->load(std::memory_order_acquire)) return 0;
      }
      break;
  }
  return ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

}  // namespace nv::win
