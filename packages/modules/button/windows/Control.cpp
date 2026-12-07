// Win32 native `BUTTON` control (`L"BUTTON"`), DPI font scaling, clipping, `NM_CUSTOMDRAW`
// variant/tint styling, and `BN_CLICKED` dispatch for `WinButtonComponent`.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/windows/key_map.hpp>
#include <nv/windows/text_measurer.hpp>

#include <nv/host/utf16.hpp>

#include <commctrl.h>

#include <algorithm>
#include <cmath>
#include <string>
#include <utility>

namespace nv::button_windows {

namespace {

using nv::win::NvWinHost;
using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinA11yActionKind;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;

COLORREF to_colorref(host::Rgba c) noexcept { return RGB(c.r(), c.g(), c.b()); }

host::Rgba shade_color(host::Rgba c, float mul) noexcept {
  const auto ch = [mul](uint8_t v) noexcept -> uint8_t {
    return static_cast<uint8_t>(std::clamp(std::lround(static_cast<float>(v) * mul), 0L, 255L));
  };
  return host::rgba_color(ch(c.r()), ch(c.g()), ch(c.b()), c.a());
}

struct Busy {
  bool& flag;
  bool prev;
  explicit Busy(bool& f) noexcept : flag(f), prev(std::exchange(f, true)) {}
  ~Busy() { flag = prev; }
};

}  // namespace

bool WinButtonComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  return nv::win_child::focus_hwnd(handle.hwnd);
}

void WinButtonComponent::clear() noexcept {
  const Busy busy(busy_);
  for (auto& [id, e] : entries_) destroy_hwnd(e);
  by_hwnd_.clear();
  entries_.clear();
}

HWND WinButtonComponent::hwnd_for(uint32_t node_id) const noexcept {
  const auto it = entries_.find(node_id);
  return it != entries_.end() ? it->second.hwnd : nullptr;
}

void WinButtonComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  host_ = ctx.host;
  parent_ = static_cast<HWND>(ctx.parent_hwnd);
  on_tab_ = ctx.on_tab;
  window_user_ = ctx.window_user;
  if (host_ == nullptr || parent_ == nullptr) return;

  const float safe_scale =
      (std::isfinite(ctx.scale) && ctx.scale > 0.0f) ? std::clamp(ctx.scale, 0.25f, 16.0f) : 1.0f;
  const Busy busy(busy_);

  for (auto it = entries_.begin(); it != entries_.end();) {
    if (tree.find(it->first) == nullptr) {
      destroy_hwnd(it->second);
      it = entries_.erase(it);
    } else {
      ++it;
    }
  }

  for (auto& [id, e] : entries_) {
    const WinNodeVisual* v = tree.find(id);
    if (v == nullptr) continue;

    // Defer to visual children: destroy any native `BUTTON` HWND so D2D renders the child tree.
    if (e.state.defer_to_children()) {
      if (e.hwnd != nullptr) {
        destroy_hwnd(e);
        tree.set_native_view_handle(id, WinNativeViewHandle{nullptr});
      }
      continue;
    }

    const bool submit = e.state.is_submit();
    if (e.hwnd != nullptr && e.is_submit != submit) {
      const LONG_PTR cur_style = ::GetWindowLongPtrW(e.hwnd, GWL_STYLE);
      const LONG_PTR next_style = (cur_style & ~static_cast<LONG_PTR>(BS_TYPEMASK)) |
                                  static_cast<LONG_PTR>(submit ? BS_DEFPUSHBUTTON : BS_PUSHBUTTON);
      ::SendMessageW(e.hwnd, BM_SETSTYLE, static_cast<WPARAM>(next_style & 0xFFFF), TRUE);
      e.is_submit = submit;
    }

    const auto frame = tree.frame_of(id);
    if (!frame) continue;
    if (e.hwnd == nullptr) create_hwnd(id, e, submit);
    if (e.hwnd != nullptr) {
      tree.set_native_view_handle(id, WinNativeViewHandle{e.hwnd});
      update_hwnd(e, *v, *frame, safe_scale);
    }
  }
}

void WinButtonComponent::detach_native_children() noexcept {
  const Busy busy(busy_);
  for (auto& [id, e] : entries_) destroy_hwnd(e);
  by_hwnd_.clear();
  parent_ = nullptr;
  on_tab_ = nullptr;
  window_user_ = nullptr;
}

bool WinButtonComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                                               intptr_t lparam, intptr_t* out_result) {
  host_ = ctx.host;
  if (msg == WM_COMMAND) {
    if (on_command(static_cast<WPARAM>(wparam), static_cast<LPARAM>(lparam))) {
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
    return false;
  }
  if (msg == WM_NOTIFY) {
    return on_custom_draw(static_cast<LPARAM>(lparam), out_result);
  }
  return false;
}

bool WinButtonComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                            const WinNativeA11yAction& action) {
  host_ = ctx.host;
  if (host_ == nullptr) return false;
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) return false;
  if (action.kind == WinA11yActionKind::Click) {
    if (!it->second.state.effective_disabled()) {
      (void)host_->simulate_press(node_id);
    }
    return true;
  }
  return false;
}

void WinButtonComponent::destroy_hwnd(Entry& e) noexcept {
  const HWND hwnd = std::exchange(e.hwnd, nullptr);
  if (hwnd != nullptr) {
    by_hwnd_.erase(hwnd);
    if (::IsWindow(hwnd)) ::DestroyWindow(hwnd);
  }
  if (e.font != nullptr) {
    ::DeleteObject(e.font);
    e.font = nullptr;
  }
  e.font_key = FontKey{};
  e.label_sent.clear();
  e.props_synced = false;
  e.placement.reset();
}

uint32_t WinButtonComponent::node_of(HWND control) const noexcept {
  const auto it = by_hwnd_.find(control);
  return it != by_hwnd_.end() ? it->second : 0u;
}

void WinButtonComponent::create_hwnd(uint32_t node_id, Entry& e, bool is_submit) {
  const DWORD style =
      WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | (is_submit ? BS_DEFPUSHBUTTON : BS_PUSHBUTTON);
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 2000u : static_cast<uint16_t>(next_control_id_ + 1u);
  e.hwnd = ::CreateWindowExW(0, L"BUTTON", L"", style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                             nullptr);
  if (e.hwnd == nullptr) return;
  e.is_submit = is_submit;
  by_hwnd_[e.hwnd] = node_id;
  ::SetWindowSubclass(e.hwnd, &WinButtonComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
}

void WinButtonComponent::update_hwnd(Entry& e, const WinNodeVisual& v, const PaintFrame& frame, float scale) {
  const std::string display = e.state.display_label();
  if (!e.props_synced || e.label_sent != display) {
    const std::wstring wlabel = host::utf8_to_wstring_lossy(display);
    ::SetWindowTextW(e.hwnd, wlabel.c_str());
    e.label_sent = display;
  }

  const bool enabled = !e.state.effective_disabled();
  if (!e.props_synced || e.enabled_sent != enabled) {
    ::EnableWindow(e.hwnd, enabled ? TRUE : FALSE);
    e.enabled_sent = enabled;
  }

  const bool style_changed = !e.props_synced || e.style_bg_sent != e.state.background_color.packed ||
                             e.style_fg_sent != e.state.foreground_color.packed ||
                             e.style_border_sent != e.state.border_color.packed ||
                             e.style_border_w_sent != e.state.border_width ||
                             e.style_radius_sent != e.state.border_radius;
  e.style_bg_sent = e.state.background_color.packed;
  e.style_fg_sent = e.state.foreground_color.packed;
  e.style_border_sent = e.state.border_color.packed;
  e.style_border_w_sent = e.state.border_width;
  e.style_radius_sent = e.state.border_radius;
  e.props_synced = true;

  const float safe_font_size = (std::isfinite(e.state.font_size) && e.state.font_size > 0.0f)
                                   ? e.state.font_size
                                   : nv::button::policy_font_size_px(NV_BUTTON_SIZE_MD);
  const LONG height = -std::clamp<LONG>(nv::win_child::dip_to_px(safe_font_size, scale), 1, 4096);
  const uint16_t weight = e.state.font_weight;
  const std::string& family_u8 = !e.state.font_family.empty() ? e.state.font_family : v.text_style.font_family;
  const bool font_same = e.font_key.valid && e.font_key.height == height && e.font_key.weight == weight &&
                         e.font_key.family == family_u8;
  bool restyled = style_changed;
  if (!font_same) {
    const std::wstring family = host_->text_measurer().resolve_family(family_u8);
    HFONT font = ::CreateFontW(height, 0, 0, 0, std::clamp<int>(weight, 1, 1000), FALSE, FALSE, FALSE,
                               DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                               DEFAULT_PITCH | FF_DONTCARE, family.c_str());
    if (font != nullptr) {
      ::SendMessageW(e.hwnd, WM_SETFONT, reinterpret_cast<WPARAM>(font), TRUE);
      if (e.font != nullptr) ::DeleteObject(e.font);
      e.font = font;
      e.font_key = FontKey{family_u8, height, weight, true};
      restyled = true;
    }
  }
  if (restyled) ::InvalidateRect(e.hwnd, nullptr, TRUE);

  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
}

bool WinButtonComponent::on_command(WPARAM wparam, LPARAM lparam) {
  const auto control = reinterpret_cast<HWND>(lparam);
  const uint32_t id = control != nullptr ? node_of(control) : 0u;
  if (id == 0u || host_ == nullptr) return false;
  if (busy_) return true;
  if (HIWORD(wparam) != BN_CLICKED) return false;
  const auto it = entries_.find(id);
  if (it == entries_.end() || it->second.state.effective_disabled()) return true;
  NvWinHost* const host = host_;
  (void)host->simulate_press(id);
  return true;
}

bool WinButtonComponent::on_custom_draw(LPARAM lparam, intptr_t* out_result) {
  const auto* hdr = reinterpret_cast<const NMHDR*>(lparam);
  if (hdr == nullptr || hdr->code != NM_CUSTOMDRAW) return false;
  const uint32_t id = node_of(hdr->hwndFrom);
  if (id == 0u) return false;
  const auto it = entries_.find(id);
  if (it == entries_.end()) return false;
  const Entry& e = it->second;
  const auto* cd = reinterpret_cast<const NMCUSTOMDRAW*>(lparam);
  if (cd->dwDrawStage != CDDS_PREPAINT) {
    if (out_result != nullptr) *out_result = CDRF_DODEFAULT;
    return true;
  }

  HDC dc = cd->hdc;
  RECT rc = cd->rc;
  const bool pressed = (cd->uItemState & CDIS_SELECTED) != 0u;
  const bool hot = (cd->uItemState & CDIS_HOT) != 0u;
  const bool disabled = (cd->uItemState & CDIS_DISABLED) != 0u || e.state.effective_disabled();
  const bool focused = (cd->uItemState & CDIS_FOCUS) != 0u;

  host::Rgba bg = e.state.background_color;
  if (bg.a() == 0u && e.state.variant == NV_BUTTON_VARIANT_GHOST && (hot || pressed)) {
    bg = host::rgba_color(226u, 232u, 240u, 255u);
  }
  if (bg.a() > 0u) {
    if (pressed) bg = shade_color(bg, 0.85f);
    else if (hot) bg = shade_color(bg, 0.93f);
  }

  const int saved = ::SaveDC(dc);
  const int radius = std::clamp<int>(static_cast<int>(std::lround(e.state.border_radius * 2.0f)), 0,
                                     std::min<int>(rc.right - rc.left, rc.bottom - rc.top));
  HBRUSH fill_brush = bg.a() > 0u ? ::CreateSolidBrush(to_colorref(bg))
                                  : static_cast<HBRUSH>(::GetStockObject(NULL_BRUSH));
  HPEN border_pen = (e.state.has_border())
                        ? ::CreatePen(PS_SOLID, std::max<int>(1, static_cast<int>(std::lround(e.state.border_width))),
                                      to_colorref(e.state.border_color))
                        : static_cast<HPEN>(::GetStockObject(NULL_PEN));
  ::SelectObject(dc, fill_brush);
  ::SelectObject(dc, border_pen);
  if (radius > 0) {
    ::RoundRect(dc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
  } else {
    ::Rectangle(dc, rc.left, rc.top, rc.right, rc.bottom);
  }

  if (e.font != nullptr) ::SelectObject(dc, e.font);
  ::SetBkMode(dc, TRANSPARENT);
  ::SetTextColor(dc, disabled ? ::GetSysColor(COLOR_GRAYTEXT) : to_colorref(e.state.foreground_color));
  const std::wstring wlabel = host::utf8_to_wstring_lossy(e.state.display_label());
  if (!wlabel.empty()) {
    ::DrawTextW(dc, wlabel.c_str(), static_cast<int>(wlabel.size()), &rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
  }
  if (focused) {
    RECT focus_rc = rc;
    ::InflateRect(&focus_rc, -3, -3);
    ::DrawFocusRect(dc, &focus_rc);
  }

  ::RestoreDC(dc, saved);
  if (bg.a() > 0u && fill_brush != nullptr) ::DeleteObject(fill_brush);
  if (e.state.has_border() && border_pen != nullptr) ::DeleteObject(border_pen);
  if (out_result != nullptr) *out_result = CDRF_SKIPDEFAULT;
  return true;
}

LRESULT CALLBACK WinButtonComponent::control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam,
                                                  UINT_PTR node_id, DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinButtonComponent*>(self_ptr);
  const auto id = static_cast<uint32_t>(node_id);
  const auto comp_alive = self->alive_;
  const auto host_alive = self->host_ != nullptr ? self->host_->alive_token() : nullptr;
  const auto node_alive = [&] {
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
        const nv::win::MappedWinKey mk = nv::win::map_win32_key(wparam, lparam, true);
        const bool no_cmd =
            (mk.flags & (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u;
        if (wparam == VK_TAB && no_cmd && self->on_tab_ != nullptr) {
          (void)self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, mk.flags, mk.key_code);
          if (node_alive() && self->on_tab_ != nullptr) {
            self->on_tab_(self->window_user_, (mk.flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u);
          }
          return 0;
        }
        (void)self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, mk.flags, mk.key_code);
        if (!node_alive()) return 0;
        if (wparam == VK_RETURN && no_cmd) {
          if (const auto cur = self->entries_.find(id);
              cur != self->entries_.end() && !cur->second.state.effective_disabled()) {
            (void)self->host_->simulate_press(id);
          }
          return 0;
        }
      }
      break;
    }
    case WM_KEYUP:
    case WM_SYSKEYUP:
      if (self->host_ != nullptr) {
        const nv::win::MappedWinKey mk = nv::win::map_win32_key(wparam, lparam, false);
        (void)self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_UP, mk.key, mk.code, mk.flags, mk.key_code);
        if (!node_alive()) return 0;
      }
      break;
    case WM_NCDESTROY:
      ::RemoveWindowSubclass(hwnd, &WinButtonComponent::control_proc, node_id);
      if (comp_alive->load(std::memory_order_acquire)) {
        self->by_hwnd_.erase(hwnd);
        if (const auto cur = self->entries_.find(id); cur != self->entries_.end() && cur->second.hwnd == hwnd) {
          cur->second.hwnd = nullptr;
        }
      }
      break;
    default: break;
  }
  return ::DefSubclassProc(hwnd, msg, wparam, lparam);
}

}  // namespace nv::button_windows

#endif  // defined(_WIN32)
