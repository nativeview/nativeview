// Win32 native `TRACKBAR_CLASSW` (`msctls_trackbar32`) control, horizontal/vertical orientation,
// `WM_HSCROLL`/`WM_VSCROLL` -> `NV_SLIDER_EVENT_CHANGE`/`COMMIT`, and DPI clipped placement.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/windows/key_map.hpp>

#include <commctrl.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <mutex>

namespace nv::slider_windows {

namespace {

using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;
using nv::win_child::BusyGuard;

void ensure_trackbar_common_controls() noexcept {
  static std::once_flag once;
  std::call_once(once, [] {
    INITCOMMONCONTROLSEX icc{};
    icc.dwSize = sizeof(icc);
    icc.dwICC = ICC_BAR_CLASSES;
    (void)::InitCommonControlsEx(&icc);
  });
}

[[nodiscard]] int to_trackbar_pos(int logical_pos, bool vertical) noexcept {
  const int clamped = std::clamp(logical_pos, 0, nv::slider::kSliderIntRange);
  return vertical ? (nv::slider::kSliderIntRange - clamped) : clamped;
}

}  // namespace

bool WinSliderComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  return nv::win_child::focus_hwnd(handle.hwnd);
}

void WinSliderComponent::clear() noexcept { nv::win_child::clear_entries(busy_, entries_, by_hwnd_, *this); }

HWND WinSliderComponent::hwnd_for(uint32_t node_id) const noexcept {
  return nv::win_child::hwnd_for_node(entries_, node_id);
}

void WinSliderComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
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
    if (e.hwnd != nullptr && (e.vertical_sent != e.state.vertical || e.rtl_sent != e.state.rtl)) {
      destroy_hwnd(e);
    }
    if (e.hwnd == nullptr) create_hwnd(id, e, e.state.vertical, e.state.rtl);
    if (e.hwnd != nullptr) {
      tree.set_native_view_handle(id, WinNativeViewHandle{e.hwnd});
      update_hwnd(e, *frame, safe_scale);
    }
  }
}

void WinSliderComponent::detach_native_children() noexcept {
  nv::win_child::detach_children(busy_, entries_, by_hwnd_, parent_, on_tab_, window_user_, *this);
}

bool WinSliderComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                                               intptr_t lparam, intptr_t* out_result) {
  host_ = ctx.host;
  if (msg == WM_HSCROLL || msg == WM_VSCROLL) {
    if (on_scroll(static_cast<WPARAM>(wparam), static_cast<LPARAM>(lparam))) {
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
    if (HBRUSH br = nv::win_child::apply_ctl_color(reinterpret_cast<HDC>(wparam), std::nullopt,
                                                   e.state.style.visual_background, e.bg_brush, e.bg_brush_rgba)) {
      if (out_result != nullptr) *out_result = reinterpret_cast<intptr_t>(br);
      return true;
    }
  }
  return false;
}

void WinSliderComponent::destroy_hwnd(Entry& e) noexcept {
  nv::win_child::destroy_child_hwnd(e.hwnd, by_hwnd_, e.bg_brush, e.bg_brush_rgba, e.placement);
  e.pos_sent = -1;
  e.dirty_since_commit = false;
  e.props_synced = false;
}

void WinSliderComponent::create_hwnd(uint32_t node_id, Entry& e, bool vertical, bool rtl) {
  ensure_trackbar_common_controls();
  const DWORD style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | TBS_NOTICKS | (vertical ? TBS_VERT : TBS_HORZ);
  // `WS_EX_LAYOUTRTL` mirrors horizontal trackbar visuals/input natively; vertical trackbars keep
  // bottom=min / top=max via `to_trackbar_pos` inversion regardless of RTL.
  const DWORD ex_style = (!vertical && rtl) ? WS_EX_LAYOUTRTL : 0u;
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 6000u : static_cast<uint16_t>(next_control_id_ + 1u);
  e.hwnd = ::CreateWindowExW(ex_style, TRACKBAR_CLASSW, L"", style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                             nullptr);
  if (e.hwnd == nullptr) return;
  ::SendMessageW(e.hwnd, TBM_SETRANGEMIN, FALSE, 0);
  ::SendMessageW(e.hwnd, TBM_SETRANGEMAX, TRUE, nv::slider::kSliderIntRange);
  e.vertical_sent = vertical;
  e.rtl_sent = rtl;
  e.pos_sent = -1;
  e.dirty_since_commit = false;
  by_hwnd_[e.hwnd] = node_id;
  ::SetWindowSubclass(e.hwnd, &WinSliderComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
}

void WinSliderComponent::reconcile_pos(Entry& e, bool force) noexcept {
  if (e.hwnd == nullptr || !::IsWindow(e.hwnd)) return;
  const int tb_pos = to_trackbar_pos(e.state.to_int_pos(), e.state.vertical);
  if (force || !e.props_synced || e.pos_sent != tb_pos) {
    const BusyGuard busy(busy_);
    ::SendMessageW(e.hwnd, TBM_SETPOS, TRUE, tb_pos);
    e.pos_sent = tb_pos;
  }
}

void WinSliderComponent::update_hwnd(Entry& e, const PaintFrame& frame, float scale) {
  const int tb_pos = to_trackbar_pos(e.state.to_int_pos(), e.state.vertical);
  if (!e.props_synced || e.pos_sent != tb_pos) {
    ::SendMessageW(e.hwnd, TBM_SETPOS, TRUE, tb_pos);
    e.pos_sent = tb_pos;
  }
  ::SendMessageW(e.hwnd, TBM_SETLINESIZE, 0, e.state.int_single_step());
  ::SendMessageW(e.hwnd, TBM_SETPAGESIZE, 0, e.state.int_page_step());

  const bool enabled = !e.state.effective_disabled() && !e.state.has_degenerate_range();
  if (!e.props_synced || e.enabled_sent != enabled) {
    ::EnableWindow(e.hwnd, enabled ? TRUE : FALSE);
    e.enabled_sent = enabled;
  }
  e.props_synced = true;

  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
}

bool WinSliderComponent::on_scroll(WPARAM wparam, LPARAM lparam) {
  const auto control = reinterpret_cast<HWND>(lparam);
  const auto hit = control != nullptr ? by_hwnd_.find(control) : by_hwnd_.end();
  if (hit == by_hwnd_.end() || host_ == nullptr) return false;
  if (busy_) return true;
  const uint32_t id = hit->second;
  const auto it = entries_.find(id);
  if (it == entries_.end()) return true;
  if (it->second.state.effective_disabled() || it->second.state.has_degenerate_range()) {
    reconcile_pos(it->second, true);
    return true;
  }

  const auto comp_alive = alive_;
  const bool is_endtrack = LOWORD(wparam) == TB_ENDTRACK;
  const int raw_pos = static_cast<int>(::SendMessageW(control, TBM_GETPOS, 0, 0));
  it->second.pos_sent = raw_pos;

  if (is_endtrack) {
    if (!it->second.dirty_since_commit) {
      reconcile_pos(it->second, false);
      return true;
    }
    it->second.dirty_since_commit = false;
  } else {
    it->second.dirty_since_commit = true;
  }

  const int logical_pos = to_trackbar_pos(raw_pos, it->second.state.vertical);
  const float qv = is_endtrack ? it->second.last_emitted : it->second.state.from_int_pos(logical_pos);
  if (!is_endtrack) it->second.last_emitted = qv;
  const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
  const uint32_t event_id = is_endtrack ? NV_SLIDER_EVENT_COMMIT : NV_SLIDER_EVENT_CHANGE;
  (void)host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, event_id, words);
  if (comp_alive->load(std::memory_order_acquire)) {
    if (const auto cur = entries_.find(id); cur != entries_.end()) {
      const int want_tb_pos = to_trackbar_pos(cur->second.state.to_int_pos(), cur->second.state.vertical);
      if (is_endtrack || cur->second.pos_sent != want_tb_pos) {
        reconcile_pos(cur->second, true);
      }
    }
  }
  return true;
}

LRESULT CALLBACK WinSliderComponent::control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam,
                                                  UINT_PTR node_id, DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinSliderComponent*>(self_ptr);
  const auto comp_alive = self->alive_;
  const auto id = static_cast<uint32_t>(node_id);

  // Win32 vertical trackbars invert Home/End (`VK_HOME` -> top=max, `VK_END` -> bottom=min);
  // intercept on vertical sliders so Home=min and End=max (matching WAI-ARIA APG) unless Rust's
  // `KeyDown` listener consumes the key first.
  if (msg == WM_KEYDOWN && (wparam == VK_HOME || wparam == VK_END) && self->host_ != nullptr) {
    const auto it = self->entries_.find(id);
    if (it != self->entries_.end() && it->second.state.vertical) {
      const nv::win::MappedWinKey mk = nv::win::map_win32_key(wparam, lparam, true);
      const bool no_cmd =
          (mk.flags & (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u;
      if (no_cmd) {
        const bool listened = nv::win_child::node_listens_key(*self->host_, id, NV_INTERACTION_EVENT_KEY_DOWN);
        const bool dispatched =
            self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, mk.flags, mk.key_code);
        if (!comp_alive->load(std::memory_order_acquire) || self->host_ == nullptr) return 0;
        if (listened || dispatched) return 0;
        if (const auto cur = self->entries_.find(id);
            cur != self->entries_.end() && !cur->second.state.effective_disabled() &&
            !cur->second.state.has_degenerate_range()) {
          const auto [lo, hi] = cur->second.state.normalized_bounds();
          const float target = (wparam == VK_HOME) ? lo : hi;
          const float qv = nv::slider::quantize_slider_value(target, lo, hi, cur->second.state.step);
          const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
          (void)self->host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_CHANGE, words);
          if (!comp_alive->load(std::memory_order_acquire) || self->host_ == nullptr) return 0;
          (void)self->host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_COMMIT, words);
          if (comp_alive->load(std::memory_order_acquire)) {
            if (const auto after = self->entries_.find(id); after != self->entries_.end()) {
              self->reconcile_pos(after->second, true);
            }
          }
        }
        return 0;
      }
    }
  }

  return nv::win_child::handle_child_control_proc(
      hwnd, msg, wparam, lparam, node_id, &WinSliderComponent::control_proc, comp_alive, self->host_, self->on_tab_,
      self->window_user_, self->by_hwnd_, self->entries_, /*press_on_enter_space=*/false, &nv::win::map_win32_key);
}

}  // namespace nv::slider_windows

#endif  // defined(_WIN32)
