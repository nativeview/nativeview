// Win32 native `BUTTON` checkbox control (`BS_CHECKBOX`), DPI font scaling, clipping, and
// `BN_CLICKED` dispatch for `WinToggleComponent`.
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

namespace nv::toggle_windows {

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
using nv::win_child::BusyGuard;
using nv::win_child::FontKey;

}  // namespace

bool WinToggleComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  return nv::win_child::focus_hwnd(handle.hwnd);
}

void WinToggleComponent::clear() noexcept {
  const BusyGuard busy(busy_);
  for (auto& [id, e] : entries_) destroy_hwnd(e);
  by_hwnd_.clear();
  entries_.clear();
}

HWND WinToggleComponent::hwnd_for(uint32_t node_id) const noexcept {
  const auto it = entries_.find(node_id);
  return it != entries_.end() ? it->second.hwnd : nullptr;
}

void WinToggleComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  host_ = ctx.host;
  parent_ = static_cast<HWND>(ctx.parent_hwnd);
  on_tab_ = ctx.on_tab;
  window_user_ = ctx.window_user;
  if (host_ == nullptr || parent_ == nullptr) return;

  const float safe_scale =
      (std::isfinite(ctx.scale) && ctx.scale > 0.0f) ? std::clamp(ctx.scale, 0.25f, 16.0f) : 1.0f;
  const BusyGuard busy(busy_);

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

    // Defer to visual children: destroy any native checkbox HWND so D2D renders the child tree.
    if (e.state.defer_to_children()) {
      if (e.hwnd != nullptr) {
        destroy_hwnd(e);
        tree.set_native_view_handle(id, WinNativeViewHandle{nullptr});
      }
      continue;
    }

    const auto frame = tree.frame_of(id);
    if (!frame) continue;
    if (e.hwnd == nullptr) create_hwnd(id, e);
    if (e.hwnd != nullptr) {
      tree.set_native_view_handle(id, WinNativeViewHandle{e.hwnd});
      update_hwnd(e, *v, *frame, safe_scale);
    }
  }
}

void WinToggleComponent::detach_native_children() noexcept {
  const BusyGuard busy(busy_);
  for (auto& [id, e] : entries_) destroy_hwnd(e);
  by_hwnd_.clear();
  parent_ = nullptr;
  on_tab_ = nullptr;
  window_user_ = nullptr;
}

bool WinToggleComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                                               intptr_t lparam, intptr_t* out_result) {
  host_ = ctx.host;
  if (msg == WM_COMMAND) {
    if (on_command(static_cast<WPARAM>(wparam), static_cast<LPARAM>(lparam))) {
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
    return false;
  }
  if (msg == WM_CTLCOLORSTATIC) {
    if (HBRUSH br = on_ctl_color(reinterpret_cast<HDC>(wparam), reinterpret_cast<HWND>(lparam))) {
      if (out_result != nullptr) *out_result = reinterpret_cast<intptr_t>(br);
      return true;
    }
  }
  return false;
}

bool WinToggleComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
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

void WinToggleComponent::destroy_hwnd(Entry& e) noexcept {
  const HWND hwnd = std::exchange(e.hwnd, nullptr);
  if (hwnd != nullptr) {
    by_hwnd_.erase(hwnd);
    if (::IsWindow(hwnd)) ::DestroyWindow(hwnd);
  }
  if (e.font != nullptr) {
    ::DeleteObject(e.font);
    e.font = nullptr;
  }
  if (e.bg_brush != nullptr) {
    ::DeleteObject(e.bg_brush);
    e.bg_brush = nullptr;
  }
  e.bg_brush_rgba = 0u;
  e.font_key = FontKey{};
  e.label_sent.clear();
  e.props_synced = false;
  e.placement.reset();
}

uint32_t WinToggleComponent::node_of(HWND control) const noexcept {
  const auto it = by_hwnd_.find(control);
  return it != by_hwnd_.end() ? it->second : 0u;
}

void WinToggleComponent::create_hwnd(uint32_t node_id, Entry& e) {
  const DWORD style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | BS_CHECKBOX;
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 3000u : static_cast<uint16_t>(next_control_id_ + 1u);
  e.hwnd = ::CreateWindowExW(0, L"BUTTON", L"", style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                             nullptr);
  if (e.hwnd == nullptr) return;
  by_hwnd_[e.hwnd] = node_id;
  ::SetWindowSubclass(e.hwnd, &WinToggleComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
}

void WinToggleComponent::update_hwnd(Entry& e, const WinNodeVisual& v, const PaintFrame& frame, float scale) {
  if (!e.props_synced || e.checked_sent != e.state.checked) {
    ::SendMessageW(e.hwnd, BM_SETCHECK, e.state.checked ? BST_CHECKED : BST_UNCHECKED, 0);
    e.checked_sent = e.state.checked;
  }

  if (!e.props_synced || e.label_sent != e.state.label) {
    const std::wstring wlabel = host::utf8_to_wstring_lossy(e.state.label);
    ::SetWindowTextW(e.hwnd, wlabel.c_str());
    e.label_sent = e.state.label;
  }

  const bool enabled = !e.state.effective_disabled();
  if (!e.props_synced || e.enabled_sent != enabled) {
    ::EnableWindow(e.hwnd, enabled ? TRUE : FALSE);
    e.enabled_sent = enabled;
  }
  e.props_synced = true;

  const float base_font = e.state.font_size.value_or(v.text_style.font_size > 0.0f ? v.text_style.font_size : 14.0f);
  const float safe_font_size = (std::isfinite(base_font) && base_font > 0.0f) ? base_font : 14.0f;
  const LONG height = -std::clamp<LONG>(nv::win_child::dip_to_px(safe_font_size, scale), 1, 4096);
  const uint16_t weight = e.state.font_weight.value_or(v.text_style.font_weight > 0u ? v.text_style.font_weight : 400u);
  const std::string& family_u8 = !e.state.font_family.empty() ? e.state.font_family : v.text_style.font_family;
  const bool font_same = e.font_key.valid && e.font_key.height == height && e.font_key.weight == weight &&
                         e.font_key.family == family_u8;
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
    }
  }

  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
}

bool WinToggleComponent::on_command(WPARAM wparam, LPARAM lparam) {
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

HBRUSH WinToggleComponent::on_ctl_color(HDC hdc, HWND control) {
  const uint32_t id = control != nullptr ? node_of(control) : 0u;
  if (id == 0u) return nullptr;
  const auto it = entries_.find(id);
  if (it == entries_.end()) return nullptr;
  Entry& e = it->second;
  if (!e.state.text_color.has_value() && !e.state.visual_background.has_value()) return nullptr;
  if (e.state.text_color.has_value()) {
    ::SetTextColor(hdc, nv::win_child::to_colorref(*e.state.text_color));
  }
  if (e.state.visual_background.has_value()) {
    const COLORREF bg = nv::win_child::to_colorref(*e.state.visual_background);
    ::SetBkMode(hdc, OPAQUE);
    ::SetBkColor(hdc, bg);
    if (e.bg_brush == nullptr || e.bg_brush_rgba != e.state.visual_background->packed) {
      if (e.bg_brush != nullptr) ::DeleteObject(e.bg_brush);
      e.bg_brush = ::CreateSolidBrush(bg);
      e.bg_brush_rgba = e.state.visual_background->packed;
    }
    return e.bg_brush != nullptr ? e.bg_brush : static_cast<HBRUSH>(::GetStockObject(HOLLOW_BRUSH));
  }
  ::SetBkMode(hdc, TRANSPARENT);
  return static_cast<HBRUSH>(::GetStockObject(HOLLOW_BRUSH));
}

LRESULT CALLBACK WinToggleComponent::control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam,
                                                  UINT_PTR node_id, DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinToggleComponent*>(self_ptr);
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
        if ((wparam == VK_RETURN || wparam == VK_SPACE) && no_cmd) {
          const bool is_repeat = (static_cast<uint64_t>(lparam) & (1ULL << 30u)) != 0u;
          if (!is_repeat) {
            if (const auto cur = self->entries_.find(id);
                cur != self->entries_.end() && !cur->second.state.effective_disabled()) {
              (void)self->host_->simulate_press(id);
              if (!node_alive()) return 0;
            }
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
        if (wparam == VK_SPACE) return 0;
      }
      break;
    case WM_NCDESTROY:
      ::RemoveWindowSubclass(hwnd, &WinToggleComponent::control_proc, node_id);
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

}  // namespace nv::toggle_windows

#endif  // defined(_WIN32)
