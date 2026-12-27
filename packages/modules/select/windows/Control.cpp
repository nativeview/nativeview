// Win32 native `WC_COMBOBOXW` (`CBS_DROPDOWNLIST | WS_VSCROLL`) control, `WM_COMMAND`
// (`CBN_SELCHANGE`) -> `NV_SELECT_EVENT_CHANGE` with disabled-option guard and controlled snapback,
// `WS_EX_LAYOUTRTL`, DPI font scaling, and clipped placement.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/host/utf16.hpp>
#include <nv/windows/key_map.hpp>
#include <nv/windows/text_measurer.hpp>

#include <commctrl.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <string>
#include <string_view>
#include <utility>

namespace nv::select_windows {

namespace {

using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;
using nv::win_child::BusyGuard;

/// Font size the combo box shows without an authored `Typography::font_size`.
constexpr float kDefaultFontDip = 14.0f;
constexpr DWORD kComboStyle = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | CBS_DROPDOWNLIST | WS_VSCROLL | CBS_HASSTRINGS;
}  // namespace

bool WinSelectComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  return nv::win_child::focus_hwnd(handle.hwnd);
}

void WinSelectComponent::clear() noexcept {
  options_cache_.clear();
  nv::win_child::clear_entries(busy_, entries_, by_hwnd_, *this);
}

HWND WinSelectComponent::hwnd_for(uint32_t node_id) const noexcept {
  return nv::win_child::hwnd_for_node(entries_, node_id);
}

void WinSelectComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  nv::win_child::sync_rtl_child_controls<WinNativeViewHandle>(ctx, tree, *this);
}

void WinSelectComponent::detach_native_children() noexcept {
  if (probe_ != nullptr) ::DestroyWindow(std::exchange(probe_, nullptr));
  if (probe_font_ != nullptr) ::DeleteObject(std::exchange(probe_font_, nullptr));
  probe_font_key_ = nv::win_child::FontKey{};
  nv::win_child::detach_children(busy_, entries_, by_hwnd_, parent_, on_tab_, window_user_, *this);
}

bool WinSelectComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                                               intptr_t lparam, intptr_t* out_result) {
  host_ = ctx.host;
  if (msg == WM_COMMAND) {
    if (on_command(static_cast<WPARAM>(wparam), static_cast<LPARAM>(lparam))) {
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
    return false;
  }
  if (msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORSTATIC) {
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

void WinSelectComponent::destroy_hwnd(Entry& e) noexcept {
  nv::win_child::destroy_child_entry(e, by_hwnd_);
  e.sel_sent = -2;
  e.placeholder_sent.clear();
  e.options_sent.clear();
}

void WinSelectComponent::create_hwnd(uint32_t node_id, Entry& e, bool rtl) {
  nv::win_child::ensure_common_controls(ICC_STANDARD_CLASSES);
  const DWORD ex_style = rtl ? WS_EX_LAYOUTRTL : 0u;
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 7000u : static_cast<uint16_t>(next_control_id_ + 1u);
  e.hwnd = ::CreateWindowExW(ex_style, WC_COMBOBOXW, L"", kComboStyle, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                             nullptr);
  if (e.hwnd == nullptr) return;
#ifdef CB_SETMINVISIBLE
  ::SendMessageW(e.hwnd, CB_SETMINVISIBLE, 10, 0);
#endif
  e.rtl_sent = rtl;
  e.sel_sent = -2;
  e.props_synced = false;
  by_hwnd_[e.hwnd] = node_id;
  ::SetWindowSubclass(e.hwnd, &WinSelectComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
}

void WinSelectComponent::reconcile_selection(Entry& e, bool force) noexcept {
  if (e.hwnd == nullptr || !::IsWindow(e.hwnd)) return;
  const auto valid = e.state.valid_selected_index();
  const int want = valid.has_value() ? static_cast<int>(*valid) : -1;
  if (force || !e.props_synced || e.sel_sent != want) {
    const BusyGuard busy(busy_);
    ::SendMessageW(e.hwnd, CB_SETCURSEL, static_cast<WPARAM>(want), 0);
    e.sel_sent = want;
  }
}

void WinSelectComponent::update_hwnd(Entry& e, const WinNodeVisual& v, const PaintFrame& frame, float scale) {
  const bool opts_dirty = !e.props_synced || e.options_sent != e.state.options;
  if (opts_dirty) {
    ::SendMessageW(e.hwnd, CB_RESETCONTENT, 0, 0);
    for (const auto& opt : e.state.options) {
      const std::wstring wlabel = host::utf8_to_wstring_lossy(opt.label);
      ::SendMessageW(e.hwnd, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(wlabel.c_str()));
    }
    e.options_sent = e.state.options;
    e.sel_sent = -2;
  }

#ifdef CB_SETCUEBANNER
  if (!e.props_synced || e.placeholder_sent != e.state.placeholder) {
    const std::wstring wph = host::utf8_to_wstring_lossy(e.state.placeholder);
    ::SendMessageW(e.hwnd, CB_SETCUEBANNER, 0, reinterpret_cast<LPARAM>(wph.c_str()));
    e.placeholder_sent = e.state.placeholder;
  }
#endif

  reconcile_selection(e, opts_dirty);

  const bool enabled = !e.state.effective_disabled();
  if (!e.props_synced || e.enabled_sent != enabled) {
    ::EnableWindow(e.hwnd, enabled ? TRUE : FALSE);
    e.enabled_sent = enabled;
  }
  e.props_synced = true;

  const float font_dip = e.state.style.font_size.value_or(kDefaultFontDip);
  const uint16_t weight = e.state.style.font_weight.value_or(400u);
  const std::string& family_u8 = !e.state.style.font_family.empty() ? e.state.style.font_family
                                                                    : v.text_style.font_family;
  nv::win_child::apply_child_font(e.hwnd, font_dip, weight, family_u8, scale, e.font, e.font_key,
                                  [&](const std::string& fam) { return host_->text_measurer().resolve_family(fam); });

  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
}

bool WinSelectComponent::probe_native_trigger(const NvLeafMeasureInput& input, float& out_w, float& out_h) const {
  if (parent_ == nullptr || host_ == nullptr ||
      ::GetWindowThreadProcessId(parent_, nullptr) != ::GetCurrentThreadId()) {
    return false;
  }
  if (probe_ == nullptr) {
    nv::win_child::ensure_common_controls(ICC_STANDARD_CLASSES);
    // Never shown: a closed `CBS_DROPDOWNLIST` keeps the selection-field height Windows derives from
    // its font, whatever height it is created with.
    probe_ = ::CreateWindowExW(0, WC_COMBOBOXW, L"", kComboStyle & ~WS_TABSTOP, 0, 0, 200, 0, parent_, nullptr,
                               ::GetModuleHandleW(nullptr), nullptr);
    if (probe_ == nullptr) return false;
  }
  const UINT dpi = ::GetDpiForWindow(parent_);
  const float scale = dpi > 0u ? static_cast<float>(dpi) / 96.0f : 1.0f;
  float size;
  uint16_t weight;
  host::leaf_authored_font_or(input, kDefaultFontDip, 400u, size, weight);
  nv::win_child::apply_child_font(probe_, size, weight, std::string{}, scale, probe_font_, probe_font_key_,
                                  [&](const std::string& fam) { return host_->text_measurer().resolve_family(fam); });
  RECT frame{};
  COMBOBOXINFO info{};
  info.cbSize = sizeof(info);
  if (!::GetWindowRect(probe_, &frame) || !::GetComboBoxInfo(probe_, &info)) return false;
  // Border, drop-down button and item insets: everything around the selection field's text.
  const LONG chrome_px = (frame.right - frame.left) - (info.rcItem.right - info.rcItem.left) +
                         2 * ::GetSystemMetricsForDpi(SM_CXEDGE, dpi == 0u ? 96u : dpi);
  LONG text_px = 0;
  if (HDC dc = ::GetDC(probe_)) {
    const HGDIOBJ prev = ::SelectObject(dc, probe_font_);
    nv::select::for_each_trigger_label(input, [&](std::string_view label) {
      const std::wstring wlabel = host::utf8_to_wstring_lossy(label);
      SIZE extent{};
      if (::GetTextExtentPoint32W(dc, wlabel.c_str(), static_cast<int>(wlabel.size()), &extent)) {
        text_px = std::max(text_px, extent.cx);
      }
    });
    ::SelectObject(dc, prev);
    ::ReleaseDC(probe_, dc);
  }
  out_w = static_cast<float>(text_px + chrome_px) / scale;
  out_h = static_cast<float>(frame.bottom - frame.top) / scale;
  return true;
}

bool WinSelectComponent::on_command(WPARAM wparam, LPARAM lparam) {
  const auto control = reinterpret_cast<HWND>(lparam);
  const auto hit = control != nullptr ? by_hwnd_.find(control) : by_hwnd_.end();
  if (hit == by_hwnd_.end() || host_ == nullptr) return false;
  if (HIWORD(wparam) != CBN_SELCHANGE) return false;
  if (busy_) return true;

  const uint32_t id = hit->second;
  const auto it = entries_.find(id);
  if (it == entries_.end()) return true;

  const auto comp_alive = alive_;
  if (it->second.state.effective_disabled()) {
    reconcile_selection(it->second, true);
    return true;
  }

  const LRESULT raw_sel = ::SendMessageW(control, CB_GETCURSEL, 0, 0);
  if (raw_sel == CB_ERR || raw_sel < 0) {
    reconcile_selection(it->second, true);
    return true;
  }
  const auto opt_idx = static_cast<size_t>(raw_sel);
  if (opt_idx >= it->second.state.options.size() || it->second.state.is_option_disabled(opt_idx)) {
    reconcile_selection(it->second, true);
    return true;
  }

  const std::array<uint32_t, 6> words{nv::select::encode_select_index(opt_idx), 0u, 0u, 0u, 0u, 0u};
  (void)host_->dispatch_table_event(NV_TABLE_SELECT_KEY, id, NV_SELECT_EVENT_CHANGE, words);
  if (comp_alive->load(std::memory_order_acquire)) {
    if (const auto cur = entries_.find(id); cur != entries_.end()) {
      reconcile_selection(cur->second, true);
    }
  }
  return true;
}

LRESULT CALLBACK WinSelectComponent::control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam, UINT_PTR node_id,
                                                  DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinSelectComponent*>(self_ptr);
  const auto comp_alive = self->alive_;
  return nv::win_child::handle_child_control_proc(
      hwnd, msg, wparam, lparam, node_id, &WinSelectComponent::control_proc, comp_alive, self->host_, self->on_tab_,
      self->window_user_, self->by_hwnd_, self->entries_, /*press_on_enter_space=*/false, &nv::win::map_win32_key);
}

}  // namespace nv::select_windows

#endif  // defined(_WIN32)
