// Win32 native `DATETIMEPICK_CLASSW` (`SysDateTimePick32`) with `DTS_TIMEFORMAT | DTS_UPDOWN`
// (and `DTS_SHOWNONE` when `value == kTimeNone`), `DTM_SETSYSTEMTIME` / `DTM_SETRANGE`,
// `WM_NOTIFY` (`DTN_DATETIMECHANGE`) -> `NV_TIME_PICKER_EVENT_CHANGE` with controlled snapback,
// `WS_EX_LAYOUTRTL`, `WM_SETFONT`, `EnableWindow`, and clipped placement.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/windows/key_map.hpp>
#include <nv/windows/text_measurer.hpp>

#include <commctrl.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <mutex>
#include <string>

namespace nv::time_picker_windows {

namespace {

using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;
using nv::win_child::BusyGuard;

void ensure_time_picker_common_controls() noexcept {
  static std::once_flag once;
  std::call_once(once, [] {
    INITCOMMONCONTROLSEX icc{};
    icc.dwSize = sizeof(icc);
    icc.dwICC = ICC_DATE_CLASSES;
    (void)::InitCommonControlsEx(&icc);
  });
}

[[nodiscard]] SYSTEMTIME secs_to_systemtime(int32_t secs) noexcept {
  SYSTEMTIME st{};
  st.wYear = 2000u;
  st.wMonth = 1u;
  st.wDay = 1u;
  if (const auto wt = nv::time_picker::unpack_time(secs)) {
    st.wHour = static_cast<WORD>(wt->hour);
    st.wMinute = static_cast<WORD>(wt->minute);
    st.wSecond = static_cast<WORD>(wt->second);
  }
  return st;
}

[[nodiscard]] const wchar_t* win32_time_format(bool use_24h, bool include_seconds) noexcept {
  if (use_24h) return include_seconds ? L"HH:mm:ss" : L"HH:mm";
  return include_seconds ? L"h:mm:ss tt" : L"h:mm tt";
}

}  // namespace

bool WinTimePickerComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  return nv::win_child::focus_hwnd(handle.hwnd);
}

void WinTimePickerComponent::clear() noexcept { nv::win_child::clear_entries(busy_, entries_, by_hwnd_, *this); }

HWND WinTimePickerComponent::hwnd_for(uint32_t node_id) const noexcept {
  return nv::win_child::hwnd_for_node(entries_, node_id);
}

void WinTimePickerComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  {
    const BusyGuard busy(busy_);
    for (auto& [id, e] : entries_) {
      const bool want_shownone = (e.state.clamped_value() == nv::time_picker::kTimeNone);
      if (!e.state.defer_to_children() && e.hwnd != nullptr && e.shownone_sent != want_shownone) {
        destroy_hwnd(e);
      }
    }
  }
  nv::win_child::sync_rtl_child_controls<WinNativeViewHandle>(ctx, tree, *this);
}

void WinTimePickerComponent::detach_native_children() noexcept {
  nv::win_child::detach_children(busy_, entries_, by_hwnd_, parent_, on_tab_, window_user_, *this);
}

bool WinTimePickerComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t msg, uintptr_t,
                                                   intptr_t lparam, intptr_t* out_result) {
  host_ = ctx.host;
  if (msg == WM_NOTIFY) {
    if (on_notify(static_cast<LPARAM>(lparam))) {
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
  }
  return false;
}

void WinTimePickerComponent::destroy_hwnd(Entry& e) noexcept {
  nv::win_child::destroy_child_hwnd(e.hwnd, by_hwnd_, e.bg_brush, e.bg_brush_rgba, e.placement);
  if (e.font != nullptr) {
    ::DeleteObject(e.font);
    e.font = nullptr;
  }
  e.font_key = nv::win_child::FontKey{};
  e.value_sent = -2;
  e.min_sent = -2;
  e.max_sent = -2;
  e.props_synced = false;
}

void WinTimePickerComponent::create_hwnd(uint32_t node_id, Entry& e, bool rtl) {
  ensure_time_picker_common_controls();
  const bool want_shownone = (e.state.clamped_value() == nv::time_picker::kTimeNone);
  const DWORD style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | DTS_TIMEFORMAT | DTS_UPDOWN |
                      (want_shownone ? DTS_SHOWNONE : 0u);
  const DWORD ex_style = rtl ? WS_EX_LAYOUTRTL : 0u;
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 9000u : static_cast<uint16_t>(next_control_id_ + 1u);
  e.hwnd = ::CreateWindowExW(ex_style, DATETIMEPICK_CLASSW, L"", style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                             nullptr);
  if (e.hwnd == nullptr) return;
  const bool inc_secs = e.state.include_seconds();
  ::SendMessageW(e.hwnd, DTM_SETFORMATW, 0,
                 reinterpret_cast<LPARAM>(win32_time_format(e.state.use_24h, inc_secs)));
  e.rtl_sent = rtl;
  e.shownone_sent = want_shownone;
  e.use_24h_sent = e.state.use_24h;
  e.show_secs_sent = inc_secs;
  e.value_sent = -2;
  e.min_sent = -2;
  e.max_sent = -2;
  e.props_synced = false;
  by_hwnd_[e.hwnd] = node_id;
  ::SetWindowSubclass(e.hwnd, &WinTimePickerComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
}

void WinTimePickerComponent::reconcile_time(Entry& e, bool force) noexcept {
  if (e.hwnd == nullptr || !::IsWindow(e.hwnd)) return;
  const auto [lo, hi] = e.state.normalized_bounds();
  const int32_t val = e.state.clamped_value();
  const bool inc_secs = e.state.include_seconds();

  if (force || !e.props_synced || e.use_24h_sent != e.state.use_24h || e.show_secs_sent != inc_secs) {
    ::SendMessageW(e.hwnd, DTM_SETFORMATW, 0,
                   reinterpret_cast<LPARAM>(win32_time_format(e.state.use_24h, inc_secs)));
    e.use_24h_sent = e.state.use_24h;
    e.show_secs_sent = inc_secs;
  }

  if (force || !e.props_synced || e.min_sent != lo || e.max_sent != hi) {
    const BusyGuard busy(busy_);
    SYSTEMTIME range[2]{};
    WPARAM flags = 0u;
    if (lo != nv::time_picker::kTimeNone) {
      range[0] = secs_to_systemtime(lo);
      flags |= GDTR_MIN;
    }
    if (hi != nv::time_picker::kTimeNone) {
      range[1] = secs_to_systemtime(hi);
      flags |= GDTR_MAX;
    }
    ::SendMessageW(e.hwnd, DTM_SETRANGE, flags, reinterpret_cast<LPARAM>(range));
    e.min_sent = lo;
    e.max_sent = hi;
  }

  if (force || !e.props_synced || e.value_sent != val) {
    const BusyGuard busy(busy_);
    if (val != nv::time_picker::kTimeNone) {
      SYSTEMTIME st = secs_to_systemtime(val);
      ::SendMessageW(e.hwnd, DTM_SETSYSTEMTIME, GDT_VALID, reinterpret_cast<LPARAM>(&st));
    } else {
      ::SendMessageW(e.hwnd, DTM_SETSYSTEMTIME, GDT_NONE, 0);
    }
    e.value_sent = val;
  }
}

void WinTimePickerComponent::update_hwnd(Entry& e, const WinNodeVisual& v, const PaintFrame& frame, float scale) {
  reconcile_time(e, false);

  const bool enabled = !e.state.effective_disabled();
  if (!e.props_synced || e.enabled_sent != enabled) {
    ::EnableWindow(e.hwnd, enabled ? TRUE : FALSE);
    e.enabled_sent = enabled;
  }
  e.props_synced = true;

  const float font_dip = e.state.style.font_size.value_or(14.0f);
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

bool WinTimePickerComponent::on_notify(LPARAM lparam) {
  const auto* hdr = reinterpret_cast<const NMHDR*>(lparam);
  if (hdr == nullptr || hdr->code != DTN_DATETIMECHANGE) return false;
  const auto hit = hdr->hwndFrom != nullptr ? by_hwnd_.find(hdr->hwndFrom) : by_hwnd_.end();
  if (hit == by_hwnd_.end() || host_ == nullptr) return false;
  if (busy_) return true;

  const uint32_t id = hit->second;
  const auto it = entries_.find(id);
  if (it == entries_.end()) return true;

  const auto comp_alive = alive_;
  if (it->second.state.effective_disabled()) {
    reconcile_time(it->second, true);
    return true;
  }

  const auto* ch = reinterpret_cast<const NMDATETIMECHANGE*>(lparam);
  int32_t next_secs = nv::time_picker::kTimeNone;
  if (ch->dwFlags == GDT_VALID) {
    const uint8_t sec = it->second.state.include_seconds() ? static_cast<uint8_t>(ch->st.wSecond) : 0u;
    const auto packed = nv::time_picker::pack_time(static_cast<uint8_t>(ch->st.wHour),
                                                   static_cast<uint8_t>(ch->st.wMinute), sec);
    if (!packed) {
      reconcile_time(it->second, true);
      return true;
    }
    const auto [lo, hi] = it->second.state.normalized_bounds();
    next_secs = nv::time_picker::clamp_time(*packed, lo, hi);
  }

  const std::array<uint32_t, 6> words{nv::time_picker::encode_time_payload(next_secs), 0u, 0u, 0u, 0u, 0u};
  (void)host_->dispatch_table_event(NV_TABLE_TIME_PICKER_KEY, id, NV_TIME_PICKER_EVENT_CHANGE, words);
  if (comp_alive->load(std::memory_order_acquire)) {
    if (const auto cur = entries_.find(id); cur != entries_.end()) {
      reconcile_time(cur->second, true);
    }
  }
  return true;
}

LRESULT CALLBACK WinTimePickerComponent::control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam,
                                                      UINT_PTR node_id, DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinTimePickerComponent*>(self_ptr);
  const auto comp_alive = self->alive_;
  return nv::win_child::handle_child_control_proc(
      hwnd, msg, wparam, lparam, node_id, &WinTimePickerComponent::control_proc, comp_alive, self->host_, self->on_tab_,
      self->window_user_, self->by_hwnd_, self->entries_, /*press_on_enter_space=*/false, &nv::win::map_win32_key);
}

}  // namespace nv::time_picker_windows

#endif  // defined(_WIN32)
