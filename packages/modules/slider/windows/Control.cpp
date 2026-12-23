// Win32 native `TRACKBAR_CLASSW` (`msctls_trackbar32`) control, horizontal/vertical orientation,
// `WM_HSCROLL`/`WM_VSCROLL` -> `NV_SLIDER_EVENT_CHANGE`/`COMMIT`, and DPI clipped placement.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/windows/key_map.hpp>

#include <commctrl.h>

#include <algorithm>
#include <array>
#include <cmath>

namespace nv::slider_windows {

namespace {

using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;
using nv::win_child::BusyGuard;

constexpr wchar_t kFluidSliderClassName[] = L"NvFluidSliderWnd";

[[nodiscard]] COLORREF blend_colorref(nv::host::Rgba fg, COLORREF bg) noexcept {
  const uint32_t a = fg.a();
  if (a == 255u) return RGB(fg.r(), fg.g(), fg.b());
  const uint32_t inv = 255u - a;
  const uint32_t r = (static_cast<uint32_t>(fg.r()) * a + static_cast<uint32_t>(GetRValue(bg)) * inv + 127u) / 255u;
  const uint32_t g = (static_cast<uint32_t>(fg.g()) * a + static_cast<uint32_t>(GetGValue(bg)) * inv + 127u) / 255u;
  const uint32_t b = (static_cast<uint32_t>(fg.b()) * a + static_cast<uint32_t>(GetBValue(bg)) * inv + 127u) / 255u;
  return RGB(static_cast<BYTE>(r), static_cast<BYTE>(g), static_cast<BYTE>(b));
}

void ensure_fluid_class(WNDPROC proc) noexcept {
  WNDCLASSEXW wc{};
  wc.cbSize = sizeof(wc);
  if (::GetClassInfoExW(::GetModuleHandleW(nullptr), kFluidSliderClassName, &wc)) return;
  wc.style = CS_HREDRAW | CS_VREDRAW;
  wc.lpfnWndProc = proc;
  wc.hInstance = ::GetModuleHandleW(nullptr);
  wc.hCursor = ::LoadCursorW(nullptr, IDC_ARROW);
  wc.lpszClassName = kFluidSliderClassName;
  (void)::RegisterClassExW(&wc);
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
    if (e.hwnd != nullptr &&
        (e.vertical_sent != e.state.vertical || e.rtl_sent != e.state.rtl || e.fluid_sent != e.state.is_fluid())) {
      destroy_hwnd(e);
    }
    if (e.hwnd == nullptr) create_hwnd(id, e, e.state.vertical, e.state.rtl, e.state.is_fluid());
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
  e.fluid_sent = false;
  e.fluid_dragging = false;
  e.fluid_active_t = 0.0f;
  e.fluid_stretch_px = 0.0f;
  e.props_synced = false;
}

void WinSliderComponent::create_hwnd(uint32_t node_id, Entry& e, bool vertical, bool rtl, bool fluid) {
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 6000u : static_cast<uint16_t>(next_control_id_ + 1u);
  if (fluid) {
    ensure_fluid_class(&WinSliderComponent::fluid_wnd_proc);
    const DWORD style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS;
    e.hwnd = ::CreateWindowExW(0u, kFluidSliderClassName, L"", style, 0, 0, 0, 0, parent_,
                               reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                               this);
    if (e.hwnd == nullptr) return;
    ::SetWindowLongPtrW(e.hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(this));
  } else {
    nv::win_child::ensure_common_controls(ICC_BAR_CLASSES);
    const DWORD style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | TBS_NOTICKS | (vertical ? TBS_VERT : TBS_HORZ);
    // `WS_EX_LAYOUTRTL` mirrors horizontal trackbar visuals/input natively; vertical trackbars keep
    // bottom=min / top=max via `to_trackbar_pos` inversion regardless of RTL.
    const DWORD ex_style = (!vertical && rtl) ? WS_EX_LAYOUTRTL : 0u;
    e.hwnd = ::CreateWindowExW(ex_style, TRACKBAR_CLASSW, L"", style, 0, 0, 0, 0, parent_,
                               reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                               nullptr);
    if (e.hwnd == nullptr) return;
    ::SendMessageW(e.hwnd, TBM_SETRANGEMIN, FALSE, 0);
    ::SendMessageW(e.hwnd, TBM_SETRANGEMAX, TRUE, nv::slider::kSliderIntRange);
    ::SetWindowSubclass(e.hwnd, &WinSliderComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
  }
  e.vertical_sent = vertical;
  e.rtl_sent = rtl;
  e.fluid_sent = fluid;
  e.pos_sent = -1;
  e.dirty_since_commit = false;
  e.fluid_dragging = false;
  e.fluid_active_t = 0.0f;
  e.fluid_stretch_px = 0.0f;
  by_hwnd_[e.hwnd] = node_id;
}

void WinSliderComponent::reconcile_pos(Entry& e, bool force) noexcept {
  if (e.hwnd == nullptr || !::IsWindow(e.hwnd)) return;
  if (e.fluid_sent) {
    ::InvalidateRect(e.hwnd, nullptr, FALSE);
    return;
  }
  const int tb_pos = to_trackbar_pos(e.state.to_int_pos(), e.state.vertical);
  if (force || !e.props_synced || e.pos_sent != tb_pos) {
    const BusyGuard busy(busy_);
    ::SendMessageW(e.hwnd, TBM_SETPOS, TRUE, tb_pos);
    e.pos_sent = tb_pos;
  }
}

void WinSliderComponent::update_hwnd(Entry& e, const PaintFrame& frame, float scale) {
  e.scale_sent = scale;
  const bool enabled = !e.state.effective_disabled() && !e.state.has_degenerate_range();
  if (!e.fluid_sent) {
    const int tb_pos = to_trackbar_pos(e.state.to_int_pos(), e.state.vertical);
    if (!e.props_synced || e.pos_sent != tb_pos) {
      ::SendMessageW(e.hwnd, TBM_SETPOS, TRUE, tb_pos);
      e.pos_sent = tb_pos;
    }
    ::SendMessageW(e.hwnd, TBM_SETLINESIZE, 0, e.state.int_single_step());
    ::SendMessageW(e.hwnd, TBM_SETPAGESIZE, 0, e.state.int_page_step());
  }
  if (!e.props_synced || e.enabled_sent != enabled) {
    ::EnableWindow(e.hwnd, enabled ? TRUE : FALSE);
    e.enabled_sent = enabled;
  }
  e.props_synced = true;

  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
  if (e.fluid_sent) ::InvalidateRect(e.hwnd, nullptr, FALSE);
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
          const float qv = cur->second.state.quantize(target);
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

void WinSliderComponent::paint_fluid_hwnd(HWND hwnd, const Entry& e) const noexcept {
  PAINTSTRUCT ps{};
  HDC hdc = ::BeginPaint(hwnd, &ps);
  if (hdc == nullptr) return;
  RECT rc{};
  ::GetClientRect(hwnd, &rc);
  const float scale = (std::isfinite(e.scale_sent) && e.scale_sent > 0.0f) ? e.scale_sent : 1.0f;
  const COLORREF bg_color = ::GetSysColor(COLOR_WINDOW);
  ::FillRect(hdc, &rc, ::GetSysColorBrush(COLOR_WINDOW));

  const float w = static_cast<float>(rc.right - rc.left) / scale;
  const float h = static_cast<float>(rc.bottom - rc.top) / scale;
  const nv::slider::SliderEntry paint_entry = e.state.to_paint_entry();
  const auto geom = nv::slider::compute_slider_geometry(paint_entry, w, h, e.fluid_active_t, e.fluid_stretch_px);
  if (geom) {
    const auto sx = [&](float v) noexcept { return static_cast<int>(std::lround(v * scale)); };
    const int rad_d = std::max(1, sx(geom->rail_radius * 2.0f));
    const HGDIOBJ prev_pen = ::SelectObject(hdc, ::GetStockObject(NULL_PEN));
    if (geom->draw_inactive) {
      HBRUSH trk = ::CreateSolidBrush(blend_colorref(geom->track_color, bg_color));
      const HGDIOBJ prev_br = ::SelectObject(hdc, trk);
      ::RoundRect(hdc, sx(geom->inactive_x), sx(geom->inactive_y), sx(geom->inactive_x + geom->inactive_w) + 1,
                  sx(geom->inactive_y + geom->inactive_h) + 1, rad_d, rad_d);
      ::SelectObject(hdc, prev_br);
      ::DeleteObject(trk);
    }
    if (geom->draw_fill) {
      HRGN clip = ::CreateRoundRectRgn(sx(geom->track_x), sx(geom->track_y), sx(geom->track_x + geom->track_w) + 1,
                                       sx(geom->track_y + geom->track_h) + 1, rad_d, rad_d);
      if (clip != nullptr) ::SelectClipRgn(hdc, clip);
      HBRUSH fl = ::CreateSolidBrush(blend_colorref(geom->fill_color, bg_color));
      RECT fr{sx(geom->fill_x), sx(geom->fill_y), sx(geom->fill_x + geom->fill_w), sx(geom->fill_y + geom->fill_h)};
      ::FillRect(hdc, &fr, fl);
      ::DeleteObject(fl);
      if (clip != nullptr) {
        ::SelectClipRgn(hdc, nullptr);
        ::DeleteObject(clip);
      }
    }
    if (paint_entry.tick_count >= 2u && geom->tick_radius > 0.0f) {
      HBRUSH tb = ::CreateSolidBrush(blend_colorref(geom->tick_color, bg_color));
      const HGDIOBJ prev_br = ::SelectObject(hdc, tb);
      const float tr = geom->tick_radius;
      const uint16_t count = std::min(paint_entry.tick_count, nv::slider::policy_max_rendered_ticks());
      for (uint16_t i = 0u; i < count; ++i) {
        const auto [tx, ty] = nv::slider::slider_tick_center(paint_entry, *geom, i, count);
        ::Ellipse(hdc, sx(tx - tr), sx(ty - tr), sx(tx + tr) + 1, sx(ty + tr) + 1);
      }
      ::SelectObject(hdc, prev_br);
      ::DeleteObject(tb);
    }
    ::SelectObject(hdc, prev_pen);
  }
  ::EndPaint(hwnd, &ps);
}

void WinSliderComponent::handle_fluid_pointer(HWND hwnd, uint32_t node_id, int px, int py) {
  if (host_ == nullptr) return;
  const auto it = entries_.find(node_id);
  if (it == entries_.end() || it->second.state.effective_disabled() || it->second.state.has_degenerate_range()) return;
  RECT rc{};
  ::GetClientRect(hwnd, &rc);
  const float scale = (std::isfinite(it->second.scale_sent) && it->second.scale_sent > 0.0f) ? it->second.scale_sent : 1.0f;
  const auto sample = nv::slider::sample_fluid_pointer(
      it->second.state, static_cast<float>(px) / scale, static_cast<float>(py) / scale,
      static_cast<float>(rc.right - rc.left) / scale, static_cast<float>(rc.bottom - rc.top) / scale);
  const auto comp_alive = alive_;
  it->second.last_emitted = sample.value;
  it->second.dirty_since_commit = true;
  const std::array<uint32_t, 6> change_words{nv::slider::encode_f32_bits(sample.value), 0u, 0u, 0u, 0u, 0u};
  (void)host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, node_id, NV_SLIDER_EVENT_CHANGE, change_words);
  if (!comp_alive->load(std::memory_order_acquire) || host_ == nullptr) return;
  if (const auto cur = entries_.find(node_id); cur != entries_.end()) {
    if (std::fabs(sample.stretch_px - cur->second.fluid_stretch_px) > 1e-3f) {
      cur->second.fluid_stretch_px = sample.stretch_px;
      const std::array<uint32_t, 6> sw{nv::slider::encode_f32_bits(sample.stretch_px), 0u, 0u, 0u, 0u, 0u};
      (void)host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, node_id, NV_SLIDER_EVENT_STRETCH, sw);
    }
    if (::IsWindow(hwnd)) ::InvalidateRect(hwnd, nullptr, FALSE);
  }
}

void WinSliderComponent::finish_fluid_drag(HWND hwnd, uint32_t node_id, bool commit) {
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) return;
  const auto comp_alive = alive_;
  const bool was_dragging = it->second.fluid_dragging;
  const bool had_stretch = std::fabs(it->second.fluid_stretch_px) > 1e-3f;
  const bool was_dirty = it->second.dirty_since_commit;
  const float last_emitted = it->second.last_emitted;
  const bool can_commit = commit && !busy_ && was_dirty && !it->second.state.effective_disabled() &&
                          !it->second.state.has_degenerate_range();
  // Clear drag/stretch/dirty BEFORE `::ReleaseCapture()` so synchronous re-entrant `WM_CAPTURECHANGED` is a no-op.
  it->second.fluid_dragging = false;
  it->second.fluid_active_t = 0.0f;
  it->second.fluid_stretch_px = 0.0f;
  it->second.dirty_since_commit = false;
  if (was_dragging && ::GetCapture() == hwnd) {
    ::ReleaseCapture();
    if (!comp_alive->load(std::memory_order_acquire)) return;
  }
  if (had_stretch && !busy_ && host_ != nullptr) {
    const std::array<uint32_t, 6> sw{nv::slider::encode_f32_bits(0.0f), 0u, 0u, 0u, 0u, 0u};
    (void)host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, node_id, NV_SLIDER_EVENT_STRETCH, sw);
    if (!comp_alive->load(std::memory_order_acquire)) return;
  }
  if (can_commit && host_ != nullptr && entries_.find(node_id) != entries_.end()) {
    const std::array<uint32_t, 6> cw{nv::slider::encode_f32_bits(last_emitted), 0u, 0u, 0u, 0u, 0u};
    (void)host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, node_id, NV_SLIDER_EVENT_COMMIT, cw);
    if (!comp_alive->load(std::memory_order_acquire)) return;
  }
  if (::IsWindow(hwnd)) ::InvalidateRect(hwnd, nullptr, FALSE);
}

bool WinSliderComponent::step_fluid_key(HWND hwnd, uint32_t node_id, WPARAM vk) {
  if (host_ == nullptr) return false;
  const auto it = entries_.find(node_id);
  if (it == entries_.end() || it->second.state.effective_disabled() || it->second.state.has_degenerate_range()) {
    return false;
  }
  const auto [lo, hi] = it->second.state.normalized_bounds();
  const float span = hi - lo;
  const float eff_step = it->second.state.effective_step();
  const float single = (std::isfinite(eff_step) && eff_step > 0.0f) ? eff_step : (span * 0.01f);
  const float page = std::max(single * 10.0f, span * 0.1f);
  const float cur = it->second.state.quantized_value();
  const float sign = (!it->second.state.vertical && it->second.state.rtl) ? -1.0f : 1.0f;
  float target = cur;
  switch (vk) {
    case VK_LEFT: target = cur - sign * single; break;
    case VK_RIGHT: target = cur + sign * single; break;
    case VK_DOWN: target = cur - single; break;
    case VK_UP: target = cur + single; break;
    case VK_NEXT: target = cur - page; break;
    case VK_PRIOR: target = cur + page; break;
    case VK_HOME: target = lo; break;
    case VK_END: target = hi; break;
    default: return false;
  }
  const float qv = it->second.state.quantize(target);
  const auto comp_alive = alive_;
  const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
  (void)host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, node_id, NV_SLIDER_EVENT_CHANGE, words);
  if (!comp_alive->load(std::memory_order_acquire) || host_ == nullptr) return true;
  (void)host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, node_id, NV_SLIDER_EVENT_COMMIT, words);
  if (::IsWindow(hwnd)) ::InvalidateRect(hwnd, nullptr, FALSE);
  return true;
}

LRESULT CALLBACK WinSliderComponent::fluid_wnd_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  auto* self = reinterpret_cast<WinSliderComponent*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
  if (self == nullptr) return ::DefWindowProcW(hwnd, msg, wparam, lparam);
  const auto hit = self->by_hwnd_.find(hwnd);
  if (hit == self->by_hwnd_.end()) return ::DefWindowProcW(hwnd, msg, wparam, lparam);
  const uint32_t id = hit->second;
  const auto comp_alive = self->alive_;
  switch (msg) {
    case WM_ERASEBKGND: return 1;
    case WM_SETFOCUS:
      if (self->host_ != nullptr) {
        (void)self->host_->dispatch_focus(id, true);
        if (!comp_alive->load(std::memory_order_acquire) || !::IsWindow(hwnd)) return 0;
      }
      return 0;
    case WM_KILLFOCUS:
      if (const auto it = self->entries_.find(id); it != self->entries_.end() && it->second.fluid_dragging) {
        self->finish_fluid_drag(hwnd, id, /*commit=*/false);
        if (!comp_alive->load(std::memory_order_acquire) || !::IsWindow(hwnd)) return 0;
      }
      if (self->host_ != nullptr) {
        (void)self->host_->dispatch_focus(id, false);
        if (!comp_alive->load(std::memory_order_acquire) || !::IsWindow(hwnd)) return 0;
      }
      return 0;
    case WM_PAINT:
      if (const auto it = self->entries_.find(id); it != self->entries_.end()) {
        self->paint_fluid_hwnd(hwnd, it->second);
        return 0;
      }
      break;
    case WM_LBUTTONDOWN:
      if (const auto it = self->entries_.find(id);
          it != self->entries_.end() && !it->second.state.effective_disabled() &&
          !it->second.state.has_degenerate_range()) {
        ::SetFocus(hwnd);
        if (!comp_alive->load(std::memory_order_acquire) || !::IsWindow(hwnd)) return 0;
        const auto cur = self->entries_.find(id);
        if (cur == self->entries_.end() || cur->second.state.effective_disabled() ||
            cur->second.state.has_degenerate_range()) {
          return 0;
        }
        ::SetCapture(hwnd);
        cur->second.fluid_dragging = true;
        cur->second.fluid_active_t = 1.0f;
        self->handle_fluid_pointer(hwnd, id, static_cast<int>(static_cast<short>(LOWORD(lparam))),
                                   static_cast<int>(static_cast<short>(HIWORD(lparam))));
        return 0;
      }
      break;
    case WM_MOUSEMOVE:
      if (const auto it = self->entries_.find(id); it != self->entries_.end() && it->second.fluid_dragging) {
        self->handle_fluid_pointer(hwnd, id, static_cast<int>(static_cast<short>(LOWORD(lparam))),
                                   static_cast<int>(static_cast<short>(HIWORD(lparam))));
        return 0;
      }
      break;
    case WM_LBUTTONUP:
      self->finish_fluid_drag(hwnd, id, /*commit=*/true);
      return 0;
    case WM_CAPTURECHANGED:
      self->finish_fluid_drag(hwnd, id, /*commit=*/false);
      return 0;
    case WM_KEYDOWN:
    case WM_SYSKEYDOWN: {
      if (self->host_ != nullptr) {
        const nv::win::MappedWinKey mk = nv::win::map_win32_key(wparam, lparam, true);
        const bool no_cmd =
            (mk.flags & (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u;
        if (wparam == VK_TAB && no_cmd && self->on_tab_ != nullptr) {
          (void)self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, mk.flags, mk.key_code);
          if (comp_alive->load(std::memory_order_acquire) && self->entries_.find(id) != self->entries_.end() &&
              ::IsWindow(hwnd) && self->on_tab_ != nullptr) {
            self->on_tab_(self->window_user_, (mk.flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u);
          }
          return 0;
        }
        const bool listened = nv::win_child::node_listens_key(*self->host_, id, NV_INTERACTION_EVENT_KEY_DOWN);
        const bool dispatched =
            self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, mk.flags, mk.key_code);
        if (!comp_alive->load(std::memory_order_acquire) || self->entries_.find(id) == self->entries_.end() ||
            !::IsWindow(hwnd)) {
          return 0;
        }
        if (listened || dispatched) return 0;
        if (msg == WM_KEYDOWN && no_cmd && self->step_fluid_key(hwnd, id, wparam)) return 0;
      }
      break;
    }
    case WM_KEYUP:
    case WM_SYSKEYUP:
      if (self->host_ != nullptr) {
        const nv::win::MappedWinKey mk = nv::win::map_win32_key(wparam, lparam, false);
        (void)self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_UP, mk.key, mk.code, mk.flags, mk.key_code);
        if (!comp_alive->load(std::memory_order_acquire) || !::IsWindow(hwnd)) return 0;
      }
      break;
    case WM_MOUSEWHEEL: {
      const short delta = GET_WHEEL_DELTA_WPARAM(wparam);
      if (delta != 0) (void)self->step_fluid_key(hwnd, id, delta > 0 ? VK_UP : VK_DOWN);
      return 0;
    }
    case WM_NCDESTROY:
      nv::win_child::on_ncdestroy_cleanup(hwnd, id, comp_alive, self->by_hwnd_, self->entries_);
      break;
    default: break;
  }
  return ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

}  // namespace nv::slider_windows

#endif  // defined(_WIN32)
