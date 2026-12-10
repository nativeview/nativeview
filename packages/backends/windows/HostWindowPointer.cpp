// `NvWinHostWindow` pointer input (Rank 5 P5b): every mouse, touch and pen sample goes to the core
// pointer stage untargeted (`NvWinHost::pointer` -> `push_pointer_raw`), which alone runs the
// top-layer press, hit testing, W3C capture, `:hover` / `:active`, `Press` and the gesture arena
// (tap vs touch scroll drag vs long press). The window keeps only OS glue: mouse capture, leave
// tracking, press focus, and the live OS gesture settings.
#include <nv/windows/host_window.hpp>

#include <windowsx.h>

namespace nv::win {

namespace {

/// Mouse messages Windows promotes from touch / pen contacts (`GetMessageExtraInfo` signature):
/// `WM_POINTER*` already delivered the contact.
bool promoted_from_touch_or_pen() noexcept {
  return (static_cast<uint64_t>(::GetMessageExtraInfo()) & 0xFFFFFF00u) == 0xFF515700u;
}

/// W3C `buttons` bitmask (1 primary, 2 secondary, 4 auxiliary) from `WM_MOUSE*` key state.
uint16_t mouse_buttons(WPARAM wparam) noexcept {
  return static_cast<uint16_t>(((wparam & MK_LBUTTON) != 0u ? 1u : 0u) | ((wparam & MK_RBUTTON) != 0u ? 2u : 0u) |
                               ((wparam & MK_MBUTTON) != 0u ? 4u : 0u));
}

}  // namespace

void NvWinHostWindow::report_gesture_settings() {
  // Win32 drag rectangle (`SM_CXDRAG`, device px, centered on the press) and double-click time; the
  // touch slop and long-press time keep the `GESTURE_POLICY` defaults (`0`).
  NvGestureSettings s{};
  s.mouse_drag_slop_px = dip(::GetSystemMetrics(SM_CXDRAG)) * 0.5f;
  s.double_tap_ms = static_cast<NvDurationMs>(::GetDoubleClickTime());
  (void)host_->session().set_gesture_settings(&s);
  BOOL client_anim = TRUE;
  if (::SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &client_anim, 0) != 0) {
    (void)host_->session().set_reduced_motion(client_anim == FALSE);
  }
}

LRESULT NvWinHostWindow::on_mouse(UINT msg, WPARAM wparam, LPARAM lparam) {
  if (promoted_from_touch_or_pen()) return 0;
  const float x = dip(GET_X_LPARAM(lparam)), y = dip(GET_Y_LPARAM(lparam));
  const uint16_t buttons = mouse_buttons(wparam);
  const uint64_t ts_us = static_cast<uint64_t>(static_cast<uint32_t>(::GetMessageTime())) * 1000ULL;
  switch (msg) {
    case WM_LBUTTONDOWN:
    case WM_RBUTTONDOWN:
    case WM_MBUTTONDOWN: {
      const uint8_t button = msg == WM_LBUTTONDOWN ? 0u : (msg == WM_RBUTTONDOWN ? 2u : 1u);
      const auto alive = alive_;
      if (host_->focus_target(x, y).has_value()) {
        ::SetFocus(hwnd_);  // clicking the surface blurs a focused text input (may destroy `this`)
        if (!alive->load(std::memory_order_acquire)) return 0;
      }
      ::SetCapture(hwnd_);  // the release arrives here even outside the window
      const uint32_t outcome = host_->pointer(NV_INTERACTION_EVENT_POINTER_DOWN, x, y, 1u, NV_POINTER_TYPE_MOUSE,
                                              button, buttons, nullptr, ts_us);
      if (!alive->load(std::memory_order_acquire)) return 0;
      if (button == 0u && (outcome & (NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CONSUMED)) == 0u) {
        press_focus(x, y);
      }
      return 0;
    }
    case WM_LBUTTONUP:
    case WM_RBUTTONUP:
    case WM_MBUTTONUP: {
      const uint8_t button = msg == WM_LBUTTONUP ? 0u : (msg == WM_RBUTTONUP ? 2u : 1u);
      const auto alive = alive_;
      (void)host_->pointer(NV_INTERACTION_EVENT_POINTER_UP, x, y, 1u, NV_POINTER_TYPE_MOUSE, button, buttons, nullptr,
                           ts_us);
      if (!alive->load(std::memory_order_acquire)) return 0;
      if (buttons == 0u && ::GetCapture() == hwnd_) {
        releasing_capture_ = true;
        ::ReleaseCapture();
        releasing_capture_ = false;
      }
      return 0;
    }
    case WM_MOUSEMOVE:
      if (!tracking_leave_) {
        TRACKMOUSEEVENT tme{sizeof(TRACKMOUSEEVENT), TME_LEAVE, hwnd_, 0};
        tracking_leave_ = ::TrackMouseEvent(&tme) != FALSE;
      }
      (void)host_->pointer(NV_INTERACTION_EVENT_POINTER_MOVE, x, y, 1u, NV_POINTER_TYPE_MOUSE, 0u, buttons, nullptr,
                           ts_us);
      return 0;
    case WM_MOUSELEAVE:
      tracking_leave_ = false;
      (void)host_->pointer(NV_INTERACTION_EVENT_POINTER_LEAVE, x, y, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u, nullptr, ts_us);
      return 0;
    default: return 0;
  }
}

bool NvWinHostWindow::on_pointer(UINT msg, WPARAM wparam) {
  const UINT32 id = GET_POINTERID_WPARAM(wparam);
  POINTER_INPUT_TYPE type = PT_POINTER;
  if (!::GetPointerType(id, &type) || (type != PT_TOUCH && type != PT_PEN)) return false;  // the mouse: WM_MOUSE*
  POINTER_INFO info{};
  if (!::GetPointerInfo(id, &info)) return false;
  POINT pt = info.ptPixelLocation;
  (void)::ScreenToClient(hwnd_, &pt);
  const float x = dip(pt.x), y = dip(pt.y);
  const uint8_t pointer_type = type == PT_PEN ? NV_POINTER_TYPE_PEN : NV_POINTER_TYPE_TOUCH;
  NvPointerExt ext{};
  if (type == PT_PEN) {
    POINTER_PEN_INFO pen{};
    if (::GetPointerPenInfo(id, &pen)) {
      ext.pressure = static_cast<float>(pen.pressure) / 1024.0f;
      ext.tilt_x = static_cast<float>(pen.tiltX);
      ext.tilt_y = static_cast<float>(pen.tiltY);
      ext.twist = static_cast<float>(pen.rotation);
    }
  } else {
    POINTER_TOUCH_INFO touch{};
    if (::GetPointerTouchInfo(id, &touch)) {
      ext.pressure = static_cast<float>(touch.pressure) / 1024.0f;
      ext.width = dip(touch.rcContact.right - touch.rcContact.left);
      ext.height = dip(touch.rcContact.bottom - touch.rcContact.top);
    }
  }
  const bool contact = IS_POINTER_INCONTACT_WPARAM(wparam);
  NvInteractionEvent kind = NV_INTERACTION_EVENT_POINTER_MOVE;
  switch (msg) {
    case WM_POINTERDOWN: kind = NV_INTERACTION_EVENT_POINTER_DOWN; break;
    case WM_POINTERUP: kind = NV_INTERACTION_EVENT_POINTER_UP; break;
    case WM_POINTERCAPTURECHANGED: kind = NV_INTERACTION_EVENT_POINTER_CANCEL; break;
    case WM_POINTERLEAVE: kind = NV_INTERACTION_EVENT_POINTER_LEAVE; break;
    default: break;  // WM_POINTERUPDATE: a move (a hovering pen moves `:hover`)
  }
  const auto alive = alive_;
  const uint64_t ts_us = static_cast<uint64_t>(info.dwTime) * 1000ULL;
  const uint32_t outcome = host_->pointer(kind, x, y, id, pointer_type, 0u, contact ? 1u : 0u,
                                          type == PT_PEN || contact ? &ext : nullptr, ts_us);
  if (!alive->load(std::memory_order_acquire)) return true;
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN && IS_POINTER_PRIMARY_WPARAM(wparam) &&
      (outcome & (NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CONSUMED)) == 0u) {
    press_focus(x, y);
  }
  return true;
}

void NvWinHostWindow::cancel_pointers() {
  const auto alive = alive_;
  kill_wheel_pinch_timer();
  (void)host_->end_wheel_pinch(true);
  if (!alive->load(std::memory_order_acquire)) return;
  (void)host_->pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, 0.0f, 0.0f, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE);
}

void NvWinHostWindow::cancel_mouse_pointer() {
  (void)host_->pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, 0.0f, 0.0f, 1u, NV_POINTER_TYPE_MOUSE);
}

void NvWinHostWindow::press_focus(float x, float y) {
  const std::optional<uint32_t> target = host_->focus_target(x, y);
  if (!target) return;  // a `keep_focus_on_press` node: focus stays where it is
  const auto alive = alive_;
  const bool focus_changed = host_->set_focused_node(*target);
  if (alive->load(std::memory_order_acquire) && focus_changed) sync_a11y_now();
}

}  // namespace nv::win
