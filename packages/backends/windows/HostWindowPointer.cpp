// `NvWinHostWindow` pointer input (Rank 5 P5b): every mouse, touch and pen sample goes to the core
// pointer stage untargeted (`NvWinHost::pointer` -> `push_pointer_raw`), which alone runs the
// top-layer press, hit testing, W3C capture, `:hover` / `:active`, `Press` and the gesture arena
// (tap vs touch scroll drag vs long press). The window keeps only OS glue: mouse capture, leave
// tracking, the OS focus, and the live OS gesture settings.
#include <nv/windows/host_window.hpp>

#include <nv/generated/nv_scene_facts.generated.hpp>
#include <nv/host/utf8.h>

#include <cstring>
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
    host_->visual_tree().components().set_reduced_motion(client_anim == FALSE);
    sync_live_paint_timer();
    (void)host_->session().set_reduced_motion(client_anim == FALSE);
  }
  DWORD pct = 100u;
  DWORD cb = sizeof(pct);
  float text_scale = 1.0f;
  if (::RegGetValueW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Accessibility", L"TextScaleFactor",
                     RRF_RT_REG_DWORD, nullptr, &pct, &cb) == ERROR_SUCCESS &&
      pct > 0u) {
    text_scale = static_cast<float>(pct) / 100.0f;
  }
  (void)host_->session().set_text_scale(text_scale);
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
      ::SetCapture(hwnd_);  // the release arrives here even outside the window
      const uint32_t outcome = dispatch_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, x, y, 1u, NV_POINTER_TYPE_MOUSE,
                                                button, buttons, nullptr, ts_us);
      if (!alive->load(std::memory_order_acquire)) return 0;
      if (button == 0u && (outcome & (NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CONSUMED)) == 0u) {
        handle_selection_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, x, y, ts_us, false);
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
      if (button == 0u && selection_.dragging()) {
        handle_selection_pointer(NV_INTERACTION_EVENT_POINTER_UP, x, y, ts_us, false);
      }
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
      if (selection_.dragging() && (buttons & 1u) != 0u) {
        handle_selection_pointer(NV_INTERACTION_EVENT_POINTER_MOVE, x, y, ts_us, false);
      }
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
  const uint32_t outcome = dispatch_pointer(kind, x, y, id, pointer_type, 0u, contact ? 1u : 0u,
                                            type == PT_PEN || contact ? &ext : nullptr, ts_us);
  if (!alive->load(std::memory_order_acquire)) return true;
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN && IS_POINTER_PRIMARY_WPARAM(wparam) &&
      (outcome & (NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CONSUMED)) == 0u) {
    handle_selection_pointer(kind, x, y, ts_us, type == PT_TOUCH);
  } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && selection_.dragging() && contact &&
             (outcome & NV_POINTER_OUTCOME_CONSUMED) == 0u) {
    handle_selection_pointer(kind, x, y, ts_us, type == PT_TOUCH);
  } else if ((kind == NV_INTERACTION_EVENT_POINTER_UP || kind == NV_INTERACTION_EVENT_POINTER_CANCEL) &&
             selection_.dragging()) {
    handle_selection_pointer(kind, x, y, ts_us, type == PT_TOUCH);
  }
  return true;
}

void NvWinHostWindow::cancel_pointers() {
  selection_.end_drag();
  const auto alive = alive_;
  kill_wheel_pinch_timer();
  (void)host_->end_wheel_pinch(true);
  if (!alive->load(std::memory_order_acquire)) return;
  (void)host_->pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, 0.0f, 0.0f, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE);
}

void NvWinHostWindow::cancel_mouse_pointer() {
  selection_.end_drag();
  (void)host_->pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, 0.0f, 0.0f, 1u, NV_POINTER_TYPE_MOUSE);
}

uint32_t NvWinHostWindow::dispatch_pointer(NvInteractionEvent kind, float x, float y, uint32_t pointer_id,
                                           uint8_t pointer_type, uint8_t button, uint16_t buttons,
                                           const NvPointerExt* ext, uint64_t ts_us) {
  const auto alive = alive_;
  const uint32_t before = host_->focused_node();
  // Win32 gives a window the keys only when it asks for them. It does not for a press that leaves the focus alone.
  const HWND keys = ::GetFocus();
  const bool takes_keys = kind == NV_INTERACTION_EVENT_POINTER_DOWN && keys != hwnd_ && ::IsChild(hwnd_, keys) == FALSE &&
                          host_->focus_target(x, y).has_value();
  const uint32_t outcome = host_->pointer(kind, x, y, pointer_id, pointer_type, button, buttons, ext, ts_us);
  if (!alive->load(std::memory_order_acquire)) return outcome;
  const uint32_t focused = host_->focused_node();
  if (focused == before && !takes_keys) return outcome;
  sync_native_focus(focused);  // may destroy `this`
  if (alive->load(std::memory_order_acquire) && focused != before) sync_a11y_now();
  return outcome;
}

void NvWinHostWindow::sync_selection_visuals() {
  bool any_changed = false;
  for (const auto& sn : selection_nodes_) {
    const WinNodeVisual* v = host_->visual_tree().find(sn.node_id);
    const bool dark = v != nullptr && v->dark_scheme;
    const auto span = selection_.span_for_node(selection_nodes_, sn.node_id, dark);
    any_changed |= host_->visual_tree().set_live_selection(sn.node_id, span);
  }
  if (any_changed && hwnd_ != nullptr) ::InvalidateRect(hwnd_, nullptr, FALSE);
}

void NvWinHostWindow::handle_selection_pointer(NvInteractionEvent kind, float x, float y, uint64_t ts_us,
                                               bool is_touch) {
  if (const auto ep = host_->visual_tree().scene_epoch()) selection_.sync_scene_epoch(*ep);
  host_->visual_tree().collect_text_nodes(selection_nodes_, selection_.scope_id());
  auto hit_text_point = [&](float px, float py, const WinNodeVisual** out_hit = nullptr) -> std::optional<std::pair<uint32_t, uint32_t>> {
    const WinNodeVisual* hit = host_->visual_tree().hit_test(px, py);
    while (hit != nullptr && hit->kind != host::NodeKind::Text) {
      hit = host_->visual_tree().parent_in_layer(hit);
    }
    if (hit == nullptr || hit->text.empty()) return std::nullopt;
    if (out_hit != nullptr) *out_hit = hit;
    for (uint32_t i = 0u; i < selection_nodes_.size(); ++i) {
      if (selection_nodes_[i].node_id != hit->id) continue;
      const auto frame = host_->visual_tree().frame_of(hit->id);
      if (!frame.has_value()) return std::nullopt;
      float ux = 0.0f, uy = 0.0f;
      if (!frame->local_point(px, py, ux, uy)) return std::nullopt;
      const float lx = ux - frame->rect.x - hit->content.x;
      const float ly = uy - frame->rect.y - hit->content.y;
      uint32_t byte_off = 0u;
      if (IDWriteTextLayout* layout = cache_.layout(host_->text_measurer(), hit->id, hit->text, hit->text_style,
                                                    hit->content.width, hit->content.height, hit->text_runs)) {
        BOOL trailing = FALSE, inside = FALSE;
        DWRITE_HIT_TEST_METRICS hm{};
        if (SUCCEEDED(layout->HitTestPoint(lx, ly, &trailing, &inside, &hm))) {
          const uint32_t u16 = hm.textPosition + (trailing ? hm.length : 0u);
          byte_off = host::utf16_index_to_utf8_byte(hit->text, u16);
        }
      }
      return std::make_pair(i, byte_off);
    }
    return std::nullopt;
  };
  bool changed = false;
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) {
    bool hit_handle = false;
    if ((is_touch || selection_.touch_handles()) && selection_.active()) {
      for (const auto& sn : selection_nodes_) {
        const WinNodeVisual* v = host_->visual_tree().find(sn.node_id);
        if (v == nullptr || !v->live_selection.has_value()) continue;
        const auto& sp = *v->live_selection;
        if (!sp.show_start_handle() && !sp.show_end_handle()) continue;
        const auto frame = host_->visual_tree().frame_of(v->id);
        float ux = 0.0f, uy = 0.0f;
        if (!frame.has_value() || !frame->local_point(x, y, ux, uy)) continue;
        const float lx = ux - frame->rect.x - v->content.x, ly = uy - frame->rect.y - v->content.y;
        IDWriteTextLayout* layout = cache_.layout(host_->text_measurer(), v->id, v->text, v->text_style,
                                                  v->content.width, v->content.height, v->text_runs);
        if (layout == nullptr) continue;
        const UINT32 u16_s = host::utf8_byte_to_utf16_index(v->text, sp.start_byte);
        const UINT32 u16_e = host::utf8_byte_to_utf16_index(v->text, sp.end_byte);
        FLOAT sx = 0.0f, sy = 0.0f, ex = 0.0f, ey = 0.0f;
        DWRITE_HIT_TEST_METRICS shm{}, ehm{};
        const bool gs = sp.show_start_handle() && SUCCEEDED(layout->HitTestTextPosition(u16_s, FALSE, &sx, &sy, &shm));
        const bool ge = sp.show_end_handle() && u16_e > 0u && SUCCEEDED(layout->HitTestTextPosition(u16_e - 1u, TRUE, &ex, &ey, &ehm));
        const host::SelectionHandles sh = host::compute_selection_handles_at(
            sx, shm.top, shm.top + shm.height, (shm.bidiLevel & 1u) != 0u,
            ex, ehm.top, ehm.top + ehm.height, (ehm.bidiLevel & 1u) != 0u, gs, ge);
        if (sh.has_start && host::hit_test_selection_handle(sh.start, lx, ly)) {
          changed = selection_.begin_handle_drag(selection_nodes_, true, lx - sh.start.x, ly - (sh.start.top_y + sh.start.bottom_y) * 0.5f);
          hit_handle = true; break;
        }
        if (sh.has_end && host::hit_test_selection_handle(sh.end, lx, ly)) {
          changed = selection_.begin_handle_drag(selection_nodes_, false, lx - sh.end.x, ly - (sh.end.top_y + sh.end.bottom_y) * 0.5f);
          hit_handle = true; break;
        }
      }
    }
    if (!hit_handle) {
      host_->visual_tree().collect_text_nodes(selection_nodes_, std::nullopt);
      const WinNodeVisual* hit_v = nullptr;
      const bool shift_extend = !is_touch && (::GetKeyState(VK_SHIFT) & 0x8000) != 0;
      if (auto hit = hit_text_point(x, y, &hit_v); hit.has_value() && hit_v != nullptr) {
        const uint32_t new_scope = hit_v->selection_area_id;
        const bool scope_changed = new_scope != selection_.scope_id();
        if (scope_changed && selection_.active()) {
          selection_.clear();
          sync_selection_visuals();
        }
        selection_.set_scope_id(new_scope);
        host_->visual_tree().collect_text_nodes(selection_nodes_, new_scope);
        hit = hit_text_point(x, y);
        if (hit) changed = selection_.begin_press(selection_nodes_, hit->first, hit->second, ts_us, x, y, is_touch, shift_extend && !scope_changed);
      } else if (selection_.active()) {
        selection_.clear();
        changed = true;
      }
    }
  } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE) {
    const auto [ax, ay] = selection_.adjust_drag_point(x, y);
    if (const auto hit = hit_text_point(ax, ay)) {
      changed = selection_.update_drag(selection_nodes_, hit->first, hit->second);
    }
  } else {
    selection_.end_drag();
  }
  if (changed) sync_selection_visuals();
}

bool NvWinHostWindow::handle_selection_key(std::string_view key, uint32_t flags) {
  if (const auto ep = host_->visual_tree().scene_epoch()) selection_.sync_scene_epoch(*ep);
  const bool primary = (flags & (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_META)) != 0u;
  const bool shift = (flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u;
  host_->visual_tree().collect_text_nodes(selection_nodes_, selection_.scope_id());
  if (primary && (key == "a" || key == "A")) {
    if (selection_.select_all(selection_nodes_)) {
      sync_selection_visuals();
      return true;
    }
    return false;
  }
  if (primary && (key == "c" || key == "C") && selection_.active()) {
    const std::string text = selection_.selected_text(selection_nodes_);
    if (!text.empty()) {
      const std::wstring wide = host::utf8_to_wstring_lossy(text);
      bool copied = false;
      if (::OpenClipboard(hwnd_) != FALSE) {
        if (::EmptyClipboard() != FALSE) {
          const size_t bytes = (wide.size() + 1u) * sizeof(wchar_t);
          if (HGLOBAL hmem = ::GlobalAlloc(GMEM_MOVEABLE, bytes); hmem != nullptr) {
            if (void* dst = ::GlobalLock(hmem); dst != nullptr) {
              std::memcpy(dst, wide.c_str(), bytes);
              ::GlobalUnlock(hmem);
              if (::SetClipboardData(CF_UNICODETEXT, hmem) != nullptr) {
                copied = true;
              } else {
                ::GlobalFree(hmem);
              }
            } else {
              ::GlobalFree(hmem);
            }
          }
        }
        ::CloseClipboard();
      }
      return copied;
    }
  }
  if (key == nv::host::CLOSE_KEY_ESCAPE && selection_.active()) {
    selection_.clear();
    sync_selection_visuals();
    return true;
  }
  if (shift && selection_.has_anchor() && selection_.extend_shift_arrow(selection_nodes_, key)) {
    sync_selection_visuals();
    return true;
  }
  return false;
}

bool NvWinHostWindow::handle_paste_clipboard(uint32_t flags) {
  if (host_ == nullptr) return false;
  const uint32_t focused = host_->focused_node();
  const uint32_t modal = host_->visual_tree().top_layer().topmost_modal();
  const uint32_t target = focused != 0u ? focused : (modal != 0u ? modal : host_->visual_tree().root_id());
  if (target == 0u || host_->is_node_disabled(target)) return false;
  std::optional<std::string> text_utf8, html_utf8;
  if (::OpenClipboard(hwnd_) != FALSE) {
    if (HANDLE h = ::GetClipboardData(CF_UNICODETEXT); h != nullptr) {
      if (const auto* w = static_cast<const wchar_t*>(::GlobalLock(h)); w != nullptr) {
        const int n = ::WideCharToMultiByte(CP_UTF8, 0, w, -1, nullptr, 0, nullptr, nullptr);
        if (n > 1) {
          std::string s(static_cast<size_t>(n - 1), '\0');
          ::WideCharToMultiByte(CP_UTF8, 0, w, -1, s.data(), n, nullptr, nullptr);
          text_utf8 = std::move(s);
        } else {
          text_utf8.emplace();
        }
        ::GlobalUnlock(h);
      }
    }
    static const UINT cf_html = ::RegisterClipboardFormatW(L"HTML Format");
    if (cf_html != 0u) {
      if (HANDLE h = ::GetClipboardData(cf_html); h != nullptr) {
        if (const auto* raw = static_cast<const char*>(::GlobalLock(h)); raw != nullptr) {
          const size_t cap = ::GlobalSize(h);
          const size_t len = ::strnlen(raw, cap);
          std::string_view sv(raw, len);
          if (const size_t start = sv.find("<!--StartFragment-->"); start != std::string_view::npos) {
            const size_t body = start + 20u;
            const size_t end = sv.find("<!--EndFragment-->", body);
            html_utf8 = std::string(sv.substr(body, end != std::string_view::npos ? end - body : sv.size() - body));
          } else {
            html_utf8 = std::string(sv);
          }
          ::GlobalUnlock(h);
        }
      }
    }
    ::CloseClipboard();
  }
  std::optional<std::string_view> opt_text = text_utf8 ? std::optional<std::string_view>(*text_utf8) : std::nullopt;
  std::optional<std::string_view> opt_html = html_utf8 ? std::optional<std::string_view>(*html_utf8) : std::nullopt;
  if (opt_html && nv_utf8_valid(reinterpret_cast<const uint8_t*>(opt_html->data()), opt_html->size()) == 0) {
    opt_html.reset();
  }
  bool truncated = false;
  const size_t t_len = opt_text ? opt_text->size() : 0u;
  const size_t h_len = opt_html ? opt_html->size() : 0u;
  if (t_len > NV_PASTE_MAX_PAYLOAD_BYTES - NV_PASTE_HEADER_BYTES) {
    opt_text.reset();
    opt_html.reset();
    truncated = true;
  } else if (h_len > NV_PASTE_MAX_PAYLOAD_BYTES - NV_PASTE_HEADER_BYTES - t_len) {
    opt_html.reset();
    truncated = true;
  }
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  (void)host_->dispatch_paste_ex(target, opt_text, opt_html, {}, truncated, flags, &disp);
  return host::key_default_prevented(disp);
}

}  // namespace nv::win
