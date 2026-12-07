// Win32 native tri-state `BUTTON` (`BS_3STATE`), DPI font scaling, `WM_CTLCOLORSTATIC`,
// clipped placement, and controlled `BN_CLICKED` dispatch for `WinCheckboxComponent`.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/host/utf16.hpp>
#include <nv/windows/key_map.hpp>
#include <nv/windows/text_measurer.hpp>

#include <commctrl.h>

#include <algorithm>
#include <cmath>
#include <string>

namespace nv::checkbox_windows {

namespace {

using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;
using nv::win_child::BusyGuard;
using nv::win_child::FontKey;

[[nodiscard]] WPARAM to_bst_state(uint8_t state) noexcept {
  switch (nv::checkbox::clamp_checkbox_state(state)) {
    case NV_CHECKBOX_STATE_CHECKED: return BST_CHECKED;
    case NV_CHECKBOX_STATE_INDETERMINATE: return BST_INDETERMINATE;
    default: return BST_UNCHECKED;
  }
}

}  // namespace

bool WinCheckboxComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  return nv::win_child::focus_hwnd(handle.hwnd);
}

void WinCheckboxComponent::clear() noexcept { nv::win_child::clear_entries(busy_, entries_, by_hwnd_, *this); }

HWND WinCheckboxComponent::hwnd_for(uint32_t node_id) const noexcept {
  return nv::win_child::hwnd_for_node(entries_, node_id);
}

void WinCheckboxComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  host_ = ctx.host;
  parent_ = static_cast<HWND>(ctx.parent_hwnd);
  on_tab_ = ctx.on_tab;
  window_user_ = ctx.window_user;
  if (host_ == nullptr || parent_ == nullptr) return;

  const float safe_scale =
      (std::isfinite(ctx.scale) && ctx.scale > 0.0f) ? std::clamp(ctx.scale, 0.25f, 16.0f) : 1.0f;
  const BusyGuard busy(busy_);
  nv::win_child::prune_missing_entries(tree, entries_, *this);

  for (auto& [id, e] : entries_) {
    const WinNodeVisual* v = tree.find(id);
    if (v == nullptr) continue;
    if (e.state.defer_to_children()) {
      if (e.hwnd != nullptr) {
        destroy_hwnd(e);
        tree.set_native_view_handle(id, WinNativeViewHandle{nullptr});
      }
      continue;
    }
    const auto frame = tree.frame_of(id);
    if (!frame) continue;
    if (e.hwnd != nullptr && e.rtl_sent != e.state.rtl) destroy_hwnd(e);
    if (e.hwnd == nullptr) create_hwnd(id, e);
    if (e.hwnd != nullptr) {
      tree.set_native_view_handle(id, WinNativeViewHandle{e.hwnd});
      update_hwnd(e, *v, *frame, safe_scale);
    }
  }
}

void WinCheckboxComponent::detach_native_children() noexcept {
  nv::win_child::detach_children(busy_, entries_, by_hwnd_, parent_, on_tab_, window_user_, *this);
}

bool WinCheckboxComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                                                 intptr_t lparam, intptr_t* out_result) {
  host_ = ctx.host;
  if (msg == WM_COMMAND) {
    if (nv::win_child::handle_bn_clicked(host_, busy_, by_hwnd_, entries_, static_cast<WPARAM>(wparam),
                                         static_cast<LPARAM>(lparam))) {
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
    return false;
  }
  if (msg == WM_CTLCOLORSTATIC) {
    const auto control = reinterpret_cast<HWND>(lparam);
    const auto hit = control != nullptr ? by_hwnd_.find(control) : by_hwnd_.end();
    if (hit == by_hwnd_.end()) return false;
    const auto eit = entries_.find(hit->second);
    if (eit == entries_.end()) return false;
    Entry& e = eit->second;
    if (HBRUSH br = nv::win_child::apply_ctl_color(reinterpret_cast<HDC>(wparam), e.state.style.text_color,
                                                   e.state.style.visual_background, e.bg_brush, e.bg_brush_rgba)) {
      if (out_result != nullptr) *out_result = reinterpret_cast<intptr_t>(br);
      return true;
    }
  }
  return false;
}

bool WinCheckboxComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                              const WinNativeA11yAction& action) {
  host_ = ctx.host;
  return nv::win_child::handle_click_a11y(host_, entries_, node_id, action);
}

void WinCheckboxComponent::destroy_hwnd(Entry& e) noexcept {
  nv::win_child::destroy_child_hwnd(e.hwnd, by_hwnd_, e.bg_brush, e.bg_brush_rgba, e.placement);
  if (e.font != nullptr) {
    ::DeleteObject(e.font);
    e.font = nullptr;
  }
  e.font_key = FontKey{};
  e.label_sent.clear();
  e.props_synced = false;
}

void WinCheckboxComponent::create_hwnd(uint32_t node_id, Entry& e) {
  // Controlled `BS_3STATE`: Win32 sends `BN_CLICKED` without auto-mutating the check state.
  const DWORD style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | BS_3STATE;
  const DWORD ex_style = e.state.rtl ? WS_EX_LAYOUTRTL : 0u;
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 5000u : static_cast<uint16_t>(next_control_id_ + 1u);
  e.hwnd = ::CreateWindowExW(ex_style, L"BUTTON", L"", style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                             nullptr);
  if (e.hwnd == nullptr) return;
  e.rtl_sent = e.state.rtl;
  by_hwnd_[e.hwnd] = node_id;
  ::SetWindowSubclass(e.hwnd, &WinCheckboxComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
}

void WinCheckboxComponent::update_hwnd(Entry& e, const WinNodeVisual& v, const PaintFrame& frame, float scale) {
  if (!e.props_synced || e.state_sent != e.state.state) {
    ::SendMessageW(e.hwnd, BM_SETCHECK, to_bst_state(e.state.state), 0);
    e.state_sent = e.state.state;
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

  const float base_font =
      e.state.style.font_size.value_or(v.text_style.font_size > 0.0f ? v.text_style.font_size : 14.0f);
  const uint16_t weight =
      e.state.style.font_weight.value_or(v.text_style.font_weight > 0u ? v.text_style.font_weight : 400u);
  const std::string& family_u8 = !e.state.style.font_family.empty() ? e.state.style.font_family : v.text_style.font_family;
  nv::win_child::apply_child_font(e.hwnd, base_font, weight, family_u8, scale, e.font, e.font_key,
                                  [&](const std::string& fam) { return host_->text_measurer().resolve_family(fam); });

  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
}

LRESULT CALLBACK WinCheckboxComponent::control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam,
                                                    UINT_PTR node_id, DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinCheckboxComponent*>(self_ptr);
  return nv::win_child::handle_child_control_proc(
      hwnd, msg, wparam, lparam, node_id, &WinCheckboxComponent::control_proc, self->alive_, self->host_, self->on_tab_,
      self->window_user_, self->by_hwnd_, self->entries_, /*press_on_enter_space=*/true, &nv::win::map_win32_key);
}

}  // namespace nv::checkbox_windows

#endif  // defined(_WIN32)
