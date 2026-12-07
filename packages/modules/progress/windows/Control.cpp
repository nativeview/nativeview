// Win32 native `PROGRESS_CLASSW` (`msctls_progress32`) control, marquee mode, bar tint, and DPI
// clipped placement for `WinProgressComponent`.
#include "Internal.hpp"

#if defined(_WIN32)

#include <commctrl.h>

#include <algorithm>
#include <cmath>
#include <mutex>
#include <utility>

namespace nv::progress_windows {

namespace {

using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;

void ensure_progress_common_controls() noexcept {
  static std::once_flag once;
  std::call_once(once, [] {
    INITCOMMONCONTROLSEX icc{};
    icc.dwSize = sizeof(icc);
    icc.dwICC = ICC_PROGRESS_CLASS;
    (void)::InitCommonControlsEx(&icc);
  });
}

}  // namespace

void WinProgressComponent::clear() noexcept {
  for (auto& [id, e] : entries_) destroy_hwnd(e);
  by_hwnd_.clear();
  entries_.clear();
}

HWND WinProgressComponent::hwnd_for(uint32_t node_id) const noexcept {
  const auto it = entries_.find(node_id);
  return it != entries_.end() ? it->second.hwnd : nullptr;
}

void WinProgressComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  host_ = ctx.host;
  parent_ = static_cast<HWND>(ctx.parent_hwnd);
  if (host_ == nullptr || parent_ == nullptr) return;

  const float safe_scale =
      (std::isfinite(ctx.scale) && ctx.scale > 0.0f) ? std::clamp(ctx.scale, 0.25f, 16.0f) : 1.0f;
  const int64_t now_s = host::current_epoch_seconds();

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

    // Defer to visual children: destroy any native progress HWND so D2D renders the child tree.
    if (e.state.defer_to_children()) {
      if (e.hwnd != nullptr) {
        destroy_hwnd(e);
        tree.set_native_view_handle(id, WinNativeViewHandle{nullptr});
      }
      continue;
    }

    const auto frame = tree.frame_of(id);
    if (!frame) continue;
    if (e.hwnd == nullptr) create_hwnd(id, e, e.state.indeterminate());
    if (e.hwnd != nullptr) {
      tree.set_native_view_handle(id, WinNativeViewHandle{e.hwnd});
      update_hwnd(e, *frame, safe_scale, now_s);
    }
  }
}

void WinProgressComponent::detach_native_children() noexcept {
  for (auto& [id, e] : entries_) destroy_hwnd(e);
  by_hwnd_.clear();
  parent_ = nullptr;
}

void WinProgressComponent::destroy_hwnd(Entry& e) noexcept {
  const HWND hwnd = std::exchange(e.hwnd, nullptr);
  if (hwnd != nullptr) {
    by_hwnd_.erase(hwnd);
    if (::IsWindow(hwnd)) ::DestroyWindow(hwnd);
  }
  e.indeterminate_sent = false;
  e.step_sent = -1;
  e.tint_sent.reset();
  e.props_synced = false;
  e.placement.reset();
}

void WinProgressComponent::create_hwnd(uint32_t node_id, Entry& e, bool indeterminate) {
  ensure_progress_common_controls();
  const DWORD style = WS_CHILD | WS_CLIPSIBLINGS | PBS_SMOOTH | (indeterminate ? PBS_MARQUEE : 0u);
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 4000u : static_cast<uint16_t>(next_control_id_ + 1u);
  e.hwnd = ::CreateWindowExW(0, PROGRESS_CLASSW, L"", style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                             nullptr);
  if (e.hwnd == nullptr) return;
  ::SendMessageW(e.hwnd, PBM_SETRANGE32, 0, 1000);
  if (indeterminate) {
    ::SendMessageW(e.hwnd, PBM_SETMARQUEE, TRUE, 30);
  }
  e.indeterminate_sent = indeterminate;
  by_hwnd_[e.hwnd] = node_id;
  ::SetWindowSubclass(e.hwnd, &WinProgressComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
}

void WinProgressComponent::update_hwnd(Entry& e, const PaintFrame& frame, float scale, int64_t now_s) {
  const bool ind = e.state.indeterminate();
  if (!e.props_synced || e.indeterminate_sent != ind) {
    const LONG_PTR style = ::GetWindowLongPtrW(e.hwnd, GWL_STYLE);
    const LONG_PTR next_style = ind ? (style | static_cast<LONG_PTR>(PBS_MARQUEE))
                                    : (style & ~static_cast<LONG_PTR>(PBS_MARQUEE));
    if (next_style != style) {
      ::SetWindowLongPtrW(e.hwnd, GWL_STYLE, next_style);
    }
    ::SendMessageW(e.hwnd, PBM_SETMARQUEE, ind ? TRUE : FALSE, 30);
    if (!ind) {
      ::SendMessageW(e.hwnd, PBM_SETRANGE32, 0, 1000);
    }
    e.indeterminate_sent = ind;
    e.step_sent = -1;
  }

  if (!ind) {
    const int step = e.state.step_1000_at(now_s);
    if (!e.props_synced || e.step_sent != step) {
      ::SendMessageW(e.hwnd, PBM_SETPOS, static_cast<WPARAM>(step), 0);
      e.step_sent = step;
    }
  }

  const std::optional<uint32_t> tint_packed =
      e.state.entry.tint.has_value() ? std::optional<uint32_t>(e.state.entry.tint->packed) : std::nullopt;
  if (!e.props_synced || e.tint_sent != tint_packed) {
    const LPARAM color = e.state.entry.tint.has_value()
                             ? static_cast<LPARAM>(nv::win_child::to_colorref(*e.state.entry.tint))
                             : static_cast<LPARAM>(CLR_DEFAULT);
    ::SendMessageW(e.hwnd, PBM_SETBARCOLOR, 0, color);
    e.tint_sent = tint_packed;
  }
  e.props_synced = true;

  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
}

LRESULT CALLBACK WinProgressComponent::control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam,
                                                    UINT_PTR node_id, DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinProgressComponent*>(self_ptr);
  const auto id = static_cast<uint32_t>(node_id);
  const auto comp_alive = self->alive_;
  if (msg == WM_NCDESTROY) {
    ::RemoveWindowSubclass(hwnd, &WinProgressComponent::control_proc, node_id);
    if (comp_alive->load(std::memory_order_acquire)) {
      self->by_hwnd_.erase(hwnd);
      if (const auto cur = self->entries_.find(id); cur != self->entries_.end() && cur->second.hwnd == hwnd) {
        cur->second.hwnd = nullptr;
      }
    }
  }
  return ::DefSubclassProc(hwnd, msg, wparam, lparam);
}

}  // namespace nv::progress_windows

#endif  // defined(_WIN32)
