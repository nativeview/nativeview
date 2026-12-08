// Win32 native `NvSegmentedControlWin32` child HWND: pointer segment hit-testing, RTL-aware
// keyboard Left/Right/Home/End/Space/Enter navigation with Rust `KeyDown` ownership, crisp GDI
// light/dark rendering matching `SEGMENTED_CONTROL_POLICY`, DPI font scaling, and clipped placement.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/host/utf16.hpp>
#include <nv/windows/key_map.hpp>
#include <nv/windows/text_measurer.hpp>

#include <windowsx.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <mutex>
#include <string>

namespace nv::segmented_control_windows {

namespace {

using nv::segmented_control::SegmentNavKey;
using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;

constexpr wchar_t kSegmentedClassName[] = L"NvSegmentedControlWin32";

}  // namespace

bool WinSegmentedControlComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  return nv::win_child::focus_hwnd(handle.hwnd);
}

void WinSegmentedControlComponent::clear() noexcept {
  options_cache_.clear();
  nv::win_child::clear_entries(busy_, entries_, by_hwnd_, *this);
}

HWND WinSegmentedControlComponent::hwnd_for(uint32_t node_id) const noexcept {
  return nv::win_child::hwnd_for_node(entries_, node_id);
}

void WinSegmentedControlComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  nv::win_child::sync_rtl_child_controls<WinNativeViewHandle>(ctx, tree, *this);
}

void WinSegmentedControlComponent::detach_native_children() noexcept {
  nv::win_child::detach_children(busy_, entries_, by_hwnd_, parent_, on_tab_, window_user_, *this);
}

bool WinSegmentedControlComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t, uintptr_t, intptr_t,
                                                         intptr_t*) {
  host_ = ctx.host;
  return false;
}

void WinSegmentedControlComponent::destroy_hwnd(Entry& e) noexcept {
  nv::win_child::destroy_child_hwnd(e.hwnd, by_hwnd_, e.bg_brush, e.bg_brush_rgba, e.placement);
  if (e.font != nullptr) {
    ::DeleteObject(e.font);
    e.font = nullptr;
  }
  e.font_key = nv::win_child::FontKey{};
  e.props_synced = false;
}

void WinSegmentedControlComponent::create_hwnd(uint32_t node_id, Entry& e, bool rtl) {
  static std::once_flag once;
  std::call_once(once, [] {
    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = &WinSegmentedControlComponent::window_proc;
    wc.hInstance = ::GetModuleHandleW(nullptr);
    wc.hCursor = ::LoadCursorW(nullptr, IDC_HAND);
    wc.lpszClassName = kSegmentedClassName;
    (void)::RegisterClassExW(&wc);
  });

  const DWORD style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS;
  // Omit `WS_EX_LAYOUTRTL`: `compute_segmented_geometry` and `hit_test_segment` handle RTL directly.
  const DWORD ex_style = 0u;
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 8000u : static_cast<uint16_t>(next_control_id_ + 1u);
  const std::wstring wlabel = host::utf8_to_wstring_lossy(e.state.label);
  e.hwnd = ::CreateWindowExW(ex_style, kSegmentedClassName, wlabel.c_str(), style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                             this);
  if (e.hwnd == nullptr) return;
  e.rtl_sent = rtl;
  e.props_synced = false;
  by_hwnd_[e.hwnd] = node_id;
}

void WinSegmentedControlComponent::update_hwnd(Entry& e, const WinNodeVisual& v, const PaintFrame& frame, float scale) {
  e.scale = scale;
  const bool enabled = !e.state.effective_disabled();
  if (!e.props_synced || e.enabled_sent != enabled) {
    ::EnableWindow(e.hwnd, enabled ? TRUE : FALSE);
    e.enabled_sent = enabled;
  }
  e.props_synced = true;

  const float font_dip = e.state.style.font_size.value_or(13.0f);
  const uint16_t weight = e.state.style.font_weight.value_or(500u);
  const std::string& family_u8 = !e.state.style.font_family.empty() ? e.state.style.font_family
                                                                    : v.text_style.font_family;
  nv::win_child::apply_child_font(e.hwnd, font_dip, weight, family_u8, scale, e.font, e.font_key,
                                  [&](const std::string& fam) { return host_->text_measurer().resolve_family(fam); });

  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
  ::InvalidateRect(e.hwnd, nullptr, FALSE);
}

void WinSegmentedControlComponent::dispatch_segment_index(uint32_t node_id, size_t idx) {
  if (host_ == nullptr) return;
  const auto it = entries_.find(node_id);
  if (it == entries_.end() || it->second.state.effective_disabled() || idx >= it->second.state.options.size() ||
      it->second.state.is_option_disabled(idx) || it->second.state.valid_selected_index() == idx) {
    return;
  }
  const std::array<uint32_t, 6> words{nv::segmented_control::encode_segment_index(idx), 0u, 0u, 0u, 0u, 0u};
  (void)host_->dispatch_table_event(NV_TABLE_SEGMENTED_CONTROL_KEY, node_id, NV_SEGMENTED_CONTROL_EVENT_CHANGE, words);
}

void WinSegmentedControlComponent::paint_hwnd(HWND hwnd, uint32_t node_id) noexcept {
  PAINTSTRUCT ps{};
  HDC hdc = ::BeginPaint(hwnd, &ps);
  if (hdc == nullptr) return;
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) {
    ::EndPaint(hwnd, &ps);
    return;
  }
  const Entry& e = it->second;
  RECT client{};
  ::GetClientRect(hwnd, &client);
  const float scale = (std::isfinite(e.scale) && e.scale > 0.0f) ? e.scale : 1.0f;
  const float w = static_cast<float>(client.right - client.left) / scale;
  const float h = static_cast<float>(client.bottom - client.top) / scale;
  const auto paint_entry = e.state.to_paint_entry();
  const auto geom = nv::segmented_control::compute_segmented_geometry(paint_entry, w, h);
  if (geom) {
    const auto px = [&](float dip) noexcept { return static_cast<int>(std::lround(dip * scale)); };
    const auto blend_over = [](host::Rgba fg, host::Rgba bg, float factor) noexcept {
      const float a = std::clamp((static_cast<float>(fg.a()) / 255.0f) * factor, 0.0f, 1.0f);
      const auto mix = [&](uint8_t f, uint8_t b) noexcept {
        return static_cast<uint8_t>(std::lround(static_cast<float>(f) * a + static_cast<float>(b) * (1.0f - a)));
      };
      return host::rgba_color(mix(fg.r(), bg.r()), mix(fg.g(), bg.g()), mix(fg.b(), bg.b()), 255u);
    };

    const host::Rgba track_c = e.state.style.visual_background.value_or(geom->track_color);
    const host::Rgba border_c =
        e.state.style.has_visual_border() ? *e.state.style.visual_border_color : geom->border_color;
    const float bw = e.state.style.has_visual_border() ? *e.state.style.visual_border_width : geom->border_width;
    const bool draw_track = e.state.style.visual_background.has_value() || geom->draw_track;
    const bool draw_border = e.state.style.has_visual_border() || geom->draw_border;

    HBRUSH track_br = draw_track ? ::CreateSolidBrush(nv::win_child::to_colorref(track_c)) : nullptr;
    HPEN border_pen =
        draw_border ? ::CreatePen(PS_SOLID, (std::max)(1, px(bw)),
                                  nv::win_child::to_colorref(blend_over(border_c, track_c, geom->disabled_layer_alpha)))
                    : nullptr;
    HGDIOBJ old_br = ::SelectObject(hdc, track_br != nullptr ? static_cast<HGDIOBJ>(track_br)
                                                             : ::GetStockObject(NULL_BRUSH));
    HGDIOBJ old_pen = ::SelectObject(hdc, border_pen != nullptr ? static_cast<HGDIOBJ>(border_pen)
                                                                : ::GetStockObject(NULL_PEN));
    const int rad = px(geom->outer_radius) * 2;
    ::RoundRect(hdc, client.left, client.top, client.right, client.bottom, rad, rad);

    if (geom->count > 1u && geom->seg_w > 0.0f && geom->inner_h > 0.0f) {
      const host::Rgba div_c =
          blend_over(geom->border_color, track_c, 0.7f * geom->disabled_layer_alpha);
      HPEN div_pen = ::CreatePen(PS_SOLID, (std::max)(1, px(1.0f)), nv::win_child::to_colorref(div_c));
      HGDIOBJ prev_div_p = ::SelectObject(hdc, div_pen);
      const int y0 = px(geom->inset + geom->inner_h * 0.22f);
      const int y1 = px(geom->inset + geom->inner_h * 0.78f);
      for (size_t s = 1u; s < geom->count; ++s) {
        if (geom->selected_visual_slot.has_value() &&
            (*geom->selected_visual_slot == s || *geom->selected_visual_slot == s - 1u)) {
          continue;
        }
        const int x = px(geom->inset + geom->seg_w * static_cast<float>(s));
        ::MoveToEx(hdc, x, y0, nullptr);
        ::LineTo(hdc, x, y1);
      }
      ::SelectObject(hdc, prev_div_p);
      ::DeleteObject(div_pen);
    }

    const host::Rgba pill_shown = blend_over(geom->pill_color, track_c, geom->disabled_layer_alpha);
    if (geom->selected_visual_slot.has_value() && geom->seg_w > 0.0f && geom->inner_h > 0.0f) {
      const float sx = geom->inset + geom->seg_w * static_cast<float>(*geom->selected_visual_slot);
      HBRUSH pill_br = ::CreateSolidBrush(nv::win_child::to_colorref(pill_shown));
      HGDIOBJ prev_p = ::SelectObject(hdc, ::GetStockObject(NULL_PEN));
      HGDIOBJ prev_b = ::SelectObject(hdc, pill_br);
      const int prad = px(geom->pill_radius) * 2;
      ::RoundRect(hdc, px(sx), px(geom->inset), px(sx + geom->seg_w), px(geom->inset + geom->inner_h), prad, prad);
      ::SelectObject(hdc, prev_p);
      ::SelectObject(hdc, prev_b);
      ::DeleteObject(pill_br);
    }

    ::SetBkMode(hdc, TRANSPARENT);
    HGDIOBJ old_font = e.font != nullptr ? ::SelectObject(hdc, e.font) : nullptr;
    const float opt_dis_alpha = nv::segmented_control::policy_disabled_alpha();
    for (size_t i = 0u; i < geom->count; ++i) {
      const auto rc = geom->segment_rect(i);
      const bool is_sel = geom->selected_index.has_value() && *geom->selected_index == i;
      const host::Rgba raw_fg = is_sel ? geom->active_text_color : geom->base_text_color;
      const host::Rgba surface = is_sel ? pill_shown : track_c;
      const float alpha = geom->disabled_layer_alpha * (e.state.options[i].disabled ? opt_dis_alpha : 1.0f);
      const host::Rgba fg = blend_over(raw_fg, surface, alpha);
      ::SetTextColor(hdc, nv::win_child::to_colorref(fg));
      RECT tr{px(rc.x + 2.0f), client.top, px(rc.x + rc.width - 2.0f), client.bottom};
      const std::wstring wlbl = host::utf8_to_wstring_lossy(e.state.options[i].label);
      ::DrawTextW(hdc, wlbl.c_str(), static_cast<int>(wlbl.size()), &tr,
                  DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
    }
    if (old_font != nullptr) ::SelectObject(hdc, old_font);
    ::SelectObject(hdc, old_br);
    ::SelectObject(hdc, old_pen);
    if (track_br != nullptr) ::DeleteObject(track_br);
    if (border_pen != nullptr) ::DeleteObject(border_pen);
  }
  ::EndPaint(hwnd, &ps);
}

LRESULT CALLBACK WinSegmentedControlComponent::window_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  if (msg == WM_NCCREATE) {
    const auto* cs = reinterpret_cast<const CREATESTRUCTW*>(lparam);
    if (cs != nullptr) {
      ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(cs->lpCreateParams));
    }
    return TRUE;
  }

  auto* self = reinterpret_cast<WinSegmentedControlComponent*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
  if (self == nullptr) return ::DefWindowProcW(hwnd, msg, wparam, lparam);
  const auto comp_alive = self->alive_;
  const auto hit = self->by_hwnd_.find(hwnd);
  if (hit == self->by_hwnd_.end()) return ::DefWindowProcW(hwnd, msg, wparam, lparam);
  const uint32_t id = hit->second;
  const auto host_alive = self->host_ != nullptr ? self->host_->alive_token() : nullptr;
  const auto node_alive = [&, comp_alive, host_alive] {
    return comp_alive->load(std::memory_order_acquire) &&
           (host_alive == nullptr || host_alive->load(std::memory_order_acquire)) && self->host_ != nullptr &&
           self->entries_.find(id) != self->entries_.end() && ::IsWindow(hwnd);
  };

  switch (msg) {
    case WM_PAINT:
      self->paint_hwnd(hwnd, id);
      return 0;
    case WM_ERASEBKGND:
      return 1;
    case WM_SETFOCUS:
      if (self->host_ != nullptr) {
        (void)self->host_->dispatch_focus(id, true);
        if (!node_alive()) return 0;
      }
      return 0;
    case WM_KILLFOCUS:
      if (self->host_ != nullptr) {
        (void)self->host_->dispatch_focus(id, false);
        if (!node_alive()) return 0;
      }
      return 0;
    case WM_LBUTTONDOWN: {
      ::SetFocus(hwnd);
      if (!node_alive()) return 0;
      RECT rc{};
      ::GetClientRect(hwnd, &rc);
      const float w = static_cast<float>(rc.right - rc.left);
      const float x = static_cast<float>(GET_X_LPARAM(lparam));
      const auto it = self->entries_.find(id);
      if (it != self->entries_.end() && w > 0.0f) {
        const auto seg = nv::segmented_control::hit_test_segment(
            x, w, it->second.state.options.size(), it->second.state.disabled_mask(), it->second.state.rtl,
            it->second.state.effective_disabled());
        if (seg.has_value()) {
          self->dispatch_segment_index(id, *seg);
        }
      }
      return 0;
    }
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

        const auto it = self->entries_.find(id);
        if (it != self->entries_.end() && no_cmd && !it->second.state.effective_disabled()) {
          const auto& st = it->second.state;
          std::optional<size_t> next_idx;
          if (wparam == VK_LEFT) {
            next_idx = nv::segmented_control::resolve_segment_nav(SegmentNavKey::ArrowLeft, st.valid_selected_index(),
                                                                  st.disabled_mask(), st.options.size(), st.rtl);
          } else if (wparam == VK_RIGHT) {
            next_idx = nv::segmented_control::resolve_segment_nav(SegmentNavKey::ArrowRight, st.valid_selected_index(),
                                                                  st.disabled_mask(), st.options.size(), st.rtl);
          } else if (wparam == VK_HOME) {
            next_idx = nv::segmented_control::resolve_segment_nav(SegmentNavKey::Home, st.valid_selected_index(),
                                                                  st.disabled_mask(), st.options.size(), st.rtl);
          } else if (wparam == VK_END) {
            next_idx = nv::segmented_control::resolve_segment_nav(SegmentNavKey::End, st.valid_selected_index(),
                                                                  st.disabled_mask(), st.options.size(), st.rtl);
          } else if (wparam == VK_SPACE || wparam == VK_RETURN) {
            if (!st.valid_selected_index().has_value()) {
              next_idx = nv::segmented_control::first_enabled_segment(st.disabled_mask(), st.options.size());
            }
          }
          if (next_idx.has_value()) {
            self->dispatch_segment_index(id, *next_idx);
            return 0;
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
      nv::win_child::on_ncdestroy_cleanup(hwnd, id, comp_alive, self->by_hwnd_, self->entries_);
      ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
      break;
    default: break;
  }
  return ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

}  // namespace nv::segmented_control_windows

#endif  // defined(_WIN32)
