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

void WinToggleComponent::clear() noexcept { nv::win_child::clear_entries(busy_, entries_, by_hwnd_, *this); }

HWND WinToggleComponent::hwnd_for(uint32_t node_id) const noexcept {
  return nv::win_child::hwnd_for_node(entries_, node_id);
}

void WinToggleComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  on_tab_ = ctx.on_tab;
  window_user_ = ctx.window_user;
  const BusyGuard busy(busy_);
  nv::win_child::sync_child_controls<WinNativeViewHandle>(
      ctx, tree, host_, parent_, entries_, *this,
      [&](uint32_t id, Entry& e, const WinNodeVisual& v, const PaintFrame& frame, float safe_scale) {
        if (e.hwnd == nullptr) create_hwnd(id, e);
        if (e.hwnd != nullptr) {
          tree.set_native_view_handle(id, WinNativeViewHandle{e.hwnd});
          update_hwnd(e, v, frame, safe_scale);
        }
      });
}

void WinToggleComponent::detach_native_children() noexcept {
  nv::win_child::detach_children(busy_, entries_, by_hwnd_, parent_, on_tab_, window_user_, *this);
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
  return nv::win_child::handle_click_a11y(host_, entries_, node_id, action);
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
  return nv::win_child::handle_bn_clicked(host_, busy_, by_hwnd_, entries_, wparam, lparam);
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
  return nv::win_child::handle_child_control_proc(
      hwnd, msg, wparam, lparam, node_id, &WinToggleComponent::control_proc, self->alive_, self->host_, self->on_tab_,
      self->window_user_, self->by_hwnd_, self->entries_, nv::win_child::ControlKeyActivate::EnterAndSpace,
      &nv::win::map_win32_key);
}

}  // namespace nv::toggle_windows

#endif  // defined(_WIN32)
