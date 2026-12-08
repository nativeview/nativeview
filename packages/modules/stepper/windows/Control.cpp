// Win32 native split `−` / `+` `BUTTON` pair hosted inside an `NvStepperWin32` child HWND:
// per-button boundary enabling, RTL ordering, keyboard `ArrowUp`/`Down`/`Left`/`Right`/`Home`/`End`
// with Rust `KeyDown` ownership, `WM_COMMAND` (`BN_CLICKED`) -> `Change` + `Commit`, DPI font
// scaling, and clipped placement.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/host/utf16.hpp>
#include <nv/windows/key_map.hpp>
#include <nv/windows/text_measurer.hpp>

#include <commctrl.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <mutex>
#include <string>

namespace nv::stepper_windows {

namespace {

using nv::stepper::StepperNavKey;
using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;

constexpr wchar_t kStepperClassName[] = L"NvStepperWin32";
constexpr UINT_PTR kDecBtnId = 1u;
constexpr UINT_PTR kIncBtnId = 2u;

}  // namespace

bool WinStepperComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  auto* hwnd = static_cast<HWND>(handle.hwnd);
  if (hwnd == nullptr || !::IsWindow(hwnd)) return false;
  if (const auto hit = by_hwnd_.find(hwnd); hit != by_hwnd_.end()) {
    if (const auto it = entries_.find(hit->second); it != entries_.end()) {
      if (it->second.inc_hwnd != nullptr && ::IsWindowEnabled(it->second.inc_hwnd)) {
        ::SetFocus(it->second.inc_hwnd);
        return true;
      }
      if (it->second.dec_hwnd != nullptr && ::IsWindowEnabled(it->second.dec_hwnd)) {
        ::SetFocus(it->second.dec_hwnd);
        return true;
      }
    }
  }
  return nv::win_child::focus_hwnd(handle.hwnd);
}

void WinStepperComponent::clear() noexcept { nv::win_child::clear_entries(busy_, entries_, by_hwnd_, *this); }

HWND WinStepperComponent::hwnd_for(uint32_t node_id) const noexcept {
  return nv::win_child::hwnd_for_node(entries_, node_id);
}

void WinStepperComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  nv::win_child::sync_rtl_child_controls<WinNativeViewHandle>(ctx, tree, *this);
}

void WinStepperComponent::detach_native_children() noexcept {
  nv::win_child::detach_children(busy_, entries_, by_hwnd_, parent_, on_tab_, window_user_, *this);
}

bool WinStepperComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  host_ = ctx.host;
  return false;
}

void WinStepperComponent::destroy_hwnd(Entry& e) noexcept {
  e.dec_hwnd = nullptr;
  e.inc_hwnd = nullptr;
  nv::win_child::destroy_child_hwnd(e.hwnd, by_hwnd_, e.bg_brush, e.bg_brush_rgba, e.placement);
  if (e.font != nullptr) {
    ::DeleteObject(e.font);
    e.font = nullptr;
  }
  e.font_key = nv::win_child::FontKey{};
  e.props_synced = false;
}

void WinStepperComponent::layout_buttons(Entry& e) noexcept {
  if (e.hwnd == nullptr || !::IsWindow(e.hwnd)) return;
  RECT rc{};
  ::GetClientRect(e.hwnd, &rc);
  const int w = (std::max)(0, static_cast<int>(rc.right - rc.left));
  const int h = (std::max)(0, static_cast<int>(rc.bottom - rc.top));
  const int half = w / 2;
  const int rem = w - half;
  const int dec_x = e.state.rtl ? half : 0;
  const int dec_w = e.state.rtl ? rem : half;
  const int inc_x = e.state.rtl ? 0 : half;
  const int inc_w = e.state.rtl ? half : rem;
  if (e.dec_hwnd != nullptr && ::IsWindow(e.dec_hwnd)) {
    ::MoveWindow(e.dec_hwnd, dec_x, 0, dec_w, h, TRUE);
  }
  if (e.inc_hwnd != nullptr && ::IsWindow(e.inc_hwnd)) {
    ::MoveWindow(e.inc_hwnd, inc_x, 0, inc_w, h, TRUE);
  }
}

void WinStepperComponent::create_hwnd(uint32_t node_id, Entry& e, bool rtl) {
  static std::once_flag once;
  std::call_once(once, [] {
    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = &WinStepperComponent::window_proc;
    wc.hInstance = ::GetModuleHandleW(nullptr);
    wc.hCursor = ::LoadCursorW(nullptr, IDC_ARROW);
    wc.lpszClassName = kStepperClassName;
    (void)::RegisterClassExW(&wc);
  });

  const DWORD style = WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 9500u : static_cast<uint16_t>(next_control_id_ + 1u);
  const std::wstring wlabel = host::utf8_to_wstring_lossy(e.state.label);
  HINSTANCE hinst = ::GetModuleHandleW(nullptr);
  e.hwnd = ::CreateWindowExW(0u, kStepperClassName, wlabel.c_str(), style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), hinst, this);
  if (e.hwnd == nullptr) return;

  const DWORD btn_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON;
  e.dec_hwnd = ::CreateWindowExW(0u, L"BUTTON", L"\u2212", btn_style, 0, 0, 0, 0, e.hwnd,
                                 reinterpret_cast<HMENU>(kDecBtnId), hinst, nullptr);
  e.inc_hwnd = ::CreateWindowExW(0u, L"BUTTON", L"+", btn_style, 0, 0, 0, 0, e.hwnd,
                                 reinterpret_cast<HMENU>(kIncBtnId), hinst, nullptr);
  if (e.dec_hwnd != nullptr) {
    ::SetWindowSubclass(e.dec_hwnd, &WinStepperComponent::button_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
  }
  if (e.inc_hwnd != nullptr) {
    ::SetWindowSubclass(e.inc_hwnd, &WinStepperComponent::button_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
  }

  e.rtl_sent = rtl;
  e.props_synced = false;
  by_hwnd_[e.hwnd] = node_id;
}

void WinStepperComponent::update_hwnd(Entry& e, const WinNodeVisual& v, const PaintFrame& frame, float scale) {
  const bool root_en = !e.state.effective_disabled();
  const bool dec_en = e.state.decrement_enabled();
  const bool inc_en = e.state.increment_enabled();
  if (!e.props_synced || e.enabled_sent != root_en) {
    ::EnableWindow(e.hwnd, root_en ? TRUE : FALSE);
    e.enabled_sent = root_en;
  }
  if (e.dec_hwnd != nullptr && (!e.props_synced || e.dec_enabled_sent != dec_en)) {
    ::EnableWindow(e.dec_hwnd, dec_en ? TRUE : FALSE);
    e.dec_enabled_sent = dec_en;
  }
  if (e.inc_hwnd != nullptr && (!e.props_synced || e.inc_enabled_sent != inc_en)) {
    ::EnableWindow(e.inc_hwnd, inc_en ? TRUE : FALSE);
    e.inc_enabled_sent = inc_en;
  }
  e.props_synced = true;

  const float font_dip = e.state.style.font_size.value_or(14.0f);
  const float safe_size = (std::isfinite(font_dip) && font_dip > 0.0f) ? font_dip : 14.0f;
  const LONG font_height = -std::clamp<LONG>(nv::win_child::dip_to_px(safe_size, scale), 1, 4096);
  const uint16_t weight = e.state.style.font_weight.value_or(600u);
  const std::string& family_u8 = !e.state.style.font_family.empty() ? e.state.style.font_family
                                                                    : v.text_style.font_family;
  if (!e.font_key.valid || e.font_key.height != font_height || e.font_key.weight != weight ||
      e.font_key.family != family_u8) {
    const std::wstring family = host_->text_measurer().resolve_family(family_u8);
    HFONT next = ::CreateFontW(font_height, 0, 0, 0, std::clamp<int>(weight, 1, 1000), FALSE, FALSE, FALSE,
                               DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                               DEFAULT_PITCH | FF_DONTCARE, family.c_str());
    if (next != nullptr) {
      ::SendMessageW(e.hwnd, WM_SETFONT, reinterpret_cast<WPARAM>(next), TRUE);
      if (e.dec_hwnd != nullptr) ::SendMessageW(e.dec_hwnd, WM_SETFONT, reinterpret_cast<WPARAM>(next), TRUE);
      if (e.inc_hwnd != nullptr) ::SendMessageW(e.inc_hwnd, WM_SETFONT, reinterpret_cast<WPARAM>(next), TRUE);
      if (e.font != nullptr) ::DeleteObject(e.font);
      e.font = next;
      e.font_key = nv::win_child::FontKey{family_u8, font_height, weight, true};
    }
  }

  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
  layout_buttons(e);
}

LRESULT CALLBACK WinStepperComponent::window_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  if (msg == WM_NCCREATE) {
    const auto* cs = reinterpret_cast<const CREATESTRUCTW*>(lparam);
    if (cs != nullptr) {
      ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(cs->lpCreateParams));
    }
    return TRUE;
  }

  auto* self = reinterpret_cast<WinStepperComponent*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
  if (self == nullptr) return ::DefWindowProcW(hwnd, msg, wparam, lparam);
  const auto comp_alive = self->alive_;
  const auto hit = self->by_hwnd_.find(hwnd);
  if (hit == self->by_hwnd_.end()) return ::DefWindowProcW(hwnd, msg, wparam, lparam);
  const uint32_t id = hit->second;

  switch (msg) {
    case WM_SIZE:
      if (const auto it = self->entries_.find(id); it != self->entries_.end()) {
        layout_buttons(it->second);
      }
      return 0;
    case WM_COMMAND:
      if (!self->busy_ && HIWORD(wparam) == BN_CLICKED) {
        const UINT_PTR btn_id = LOWORD(wparam);
        const int32_t delta = (btn_id == kDecBtnId) ? -1 : ((btn_id == kIncBtnId) ? 1 : 0);
        if (delta != 0) {
          if (const auto it = self->entries_.find(id); it != self->entries_.end()) {
            if (const auto next = it->second.state.step_by(delta)) {
              self->dispatch_stepper_value(id, *next);
            }
          }
          return 0;
        }
      }
      break;
    case WM_CTLCOLORBTN:
      if (const auto it = self->entries_.find(id); it != self->entries_.end()) {
        Entry& e = it->second;
        const std::optional<host::Rgba> fg =
            e.state.tint.has_value() ? e.state.tint : e.state.style.text_color;
        if (HBRUSH br = nv::win_child::apply_ctl_color(reinterpret_cast<HDC>(wparam), fg,
                                                       e.state.style.visual_background, e.bg_brush, e.bg_brush_rgba)) {
          return reinterpret_cast<LRESULT>(br);
        }
      }
      break;
    case WM_NCDESTROY:
      nv::win_child::on_ncdestroy_cleanup(hwnd, id, comp_alive, self->by_hwnd_, self->entries_);
      ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
      break;
    default: break;
  }
  return ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

LRESULT CALLBACK WinStepperComponent::button_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam, UINT_PTR node_id,
                                                  DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinStepperComponent*>(self_ptr);
  const auto comp_alive = self->alive_;
  const auto id = static_cast<uint32_t>(node_id);
  const auto host_alive = self->host_ != nullptr ? self->host_->alive_token() : nullptr;
  const auto node_alive = [&, comp_alive, host_alive] {
    return comp_alive->load(std::memory_order_acquire) &&
           (host_alive == nullptr || host_alive->load(std::memory_order_acquire)) && self->host_ != nullptr &&
           self->entries_.find(id) != self->entries_.end() && ::IsWindow(hwnd);
  };

  switch (msg) {
    case WM_SETFOCUS:
      if (self->host_ != nullptr) {
        (void)self->host_->dispatch_focus(id, true);
        if (!node_alive()) return 0;
      }
      break;
    case WM_KILLFOCUS:
      if (self->host_ != nullptr) {
        (void)self->host_->dispatch_focus(id, false);
        if (!node_alive()) return 0;
      }
      break;
    case WM_KEYDOWN:
    case WM_SYSKEYDOWN: {
      if (self->host_ != nullptr) {
        const auto mk = nv::win::map_win32_key(wparam, lparam, true);
        const bool no_cmd =
            (mk.flags & (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u;
        if (wparam == VK_TAB && no_cmd && self->on_tab_ != nullptr) {
          (void)self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, mk.flags, mk.key_code);
          if (node_alive() && self->on_tab_ != nullptr) {
            self->on_tab_(self->window_user_, (mk.flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u);
          }
          return 0;
        }
        const bool listened = nv::win_child::node_listens_key(*self->host_, id, NV_INTERACTION_EVENT_KEY_DOWN);
        const bool dispatched =
            self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, mk.flags, mk.key_code);
        if (!node_alive()) return 0;
        if (listened || dispatched) return 0;

        if (no_cmd) {
          std::optional<StepperNavKey> nav;
          switch (wparam) {
            case VK_UP: nav = StepperNavKey::ArrowUp; break;
            case VK_DOWN: nav = StepperNavKey::ArrowDown; break;
            case VK_LEFT: nav = StepperNavKey::ArrowLeft; break;
            case VK_RIGHT: nav = StepperNavKey::ArrowRight; break;
            case VK_HOME: nav = StepperNavKey::Home; break;
            case VK_END: nav = StepperNavKey::End; break;
            default: break;
          }
          if (nav.has_value()) {
            if (const auto it = self->entries_.find(id); it != self->entries_.end() && !it->second.state.effective_disabled()) {
              const auto& st = it->second.state;
              if (const auto next =
                      nv::stepper::resolve_stepper_nav(*nav, st.value, st.min, st.max, st.step, st.wraps, st.rtl)) {
                self->dispatch_stepper_value(id, *next);
                return 0;
              }
            }
          }
        }
      }
      break;
    }
    case WM_KEYUP:
    case WM_SYSKEYUP:
      if (self->host_ != nullptr) {
        const auto mk = nv::win::map_win32_key(wparam, lparam, false);
        (void)self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_UP, mk.key, mk.code, mk.flags, mk.key_code);
        if (!node_alive()) return 0;
      }
      break;
    case WM_NCDESTROY:
      ::RemoveWindowSubclass(hwnd, &WinStepperComponent::button_proc, node_id);
      break;
    default: break;
  }
  return ::DefSubclassProc(hwnd, msg, wparam, lparam);
}

}  // namespace nv::stepper_windows

#endif  // defined(_WIN32)
