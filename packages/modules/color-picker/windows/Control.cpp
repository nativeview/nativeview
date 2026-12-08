// Win32 native swatch button (`WC_BUTTONW` + `BS_OWNERDRAW`) launching `ChooseColorW` on click,
// emitting `NV_COLOR_PICKER_EVENT_CHANGE` + `NV_COLOR_PICKER_EVENT_COMMIT` with alpha preservation,
// `WM_DRAWITEM` swatch + checkerboard painting, DPI font scaling, and clipped placement.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/host/utf16.hpp>
#include <nv/windows/key_map.hpp>
#include <nv/windows/text_measurer.hpp>

#include <commctrl.h>
#include <commdlg.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <string>

namespace nv::color_picker_windows {

namespace {

using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;

}  // namespace

bool WinColorPickerComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  return nv::win_child::focus_hwnd(handle.hwnd);
}

void WinColorPickerComponent::clear() noexcept { nv::win_child::clear_entries(busy_, entries_, by_hwnd_, *this); }

HWND WinColorPickerComponent::hwnd_for(uint32_t node_id) const noexcept {
  return nv::win_child::hwnd_for_node(entries_, node_id);
}

void WinColorPickerComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  nv::win_child::sync_rtl_child_controls<WinNativeViewHandle>(ctx, tree, *this);
}

void WinColorPickerComponent::detach_native_children() noexcept {
  nv::win_child::detach_children(busy_, entries_, by_hwnd_, parent_, on_tab_, window_user_, *this);
}

bool WinColorPickerComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                                                    intptr_t lparam, intptr_t* out_result) {
  host_ = ctx.host;
  if (msg == WM_COMMAND) {
    if (on_command(static_cast<WPARAM>(wparam), static_cast<LPARAM>(lparam))) {
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
    return false;
  }
  if (msg == WM_DRAWITEM) {
    const auto* dis = reinterpret_cast<const DRAWITEMSTRUCT*>(lparam);
    if (on_draw_item(dis)) {
      if (out_result != nullptr) *out_result = TRUE;
      return true;
    }
  }
  return false;
}

void WinColorPickerComponent::destroy_hwnd(Entry& e) noexcept {
  nv::win_child::destroy_child_hwnd(e.hwnd, by_hwnd_, e.bg_brush, e.bg_brush_rgba, e.placement);
  if (e.font != nullptr) {
    ::DeleteObject(e.font);
    e.font = nullptr;
  }
  e.font_key = nv::win_child::FontKey{};
  e.props_synced = false;
}

void WinColorPickerComponent::create_hwnd(uint32_t node_id, Entry& e, bool rtl) {
  const DWORD style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | BS_PUSHBUTTON | BS_OWNERDRAW;
  const DWORD ex_style = rtl ? WS_EX_LAYOUTRTL : 0u;
  const uint16_t ctrl_id = next_control_id_;
  next_control_id_ = (next_control_id_ >= 0x7FFFu) ? 8500u : static_cast<uint16_t>(next_control_id_ + 1u);
  const std::wstring wlabel = host::utf8_to_wstring_lossy(e.state.label);
  e.hwnd = ::CreateWindowExW(ex_style, WC_BUTTONW, wlabel.c_str(), style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(ctrl_id)), ::GetModuleHandleW(nullptr),
                             nullptr);
  if (e.hwnd == nullptr) return;
  e.rtl_sent = rtl;
  e.props_synced = false;
  by_hwnd_[e.hwnd] = node_id;
  ::SetWindowSubclass(e.hwnd, &WinColorPickerComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
}

void WinColorPickerComponent::update_hwnd(Entry& e, const WinNodeVisual& v, const PaintFrame& frame, float scale) {
  e.scale = scale;
  const bool enabled = !e.state.effective_disabled();
  if (!e.props_synced || e.enabled_sent != enabled) {
    ::EnableWindow(e.hwnd, enabled ? TRUE : FALSE);
    e.enabled_sent = enabled;
  }
  e.props_synced = true;

  const float font_dip = e.state.style.font_size.value_or(12.0f);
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

bool WinColorPickerComponent::on_command(WPARAM wparam, LPARAM lparam) {
  const auto control = reinterpret_cast<HWND>(lparam);
  const auto hit = control != nullptr ? by_hwnd_.find(control) : by_hwnd_.end();
  if (hit == by_hwnd_.end() || host_ == nullptr) return false;
  if (HIWORD(wparam) != BN_CLICKED) return false;
  if (busy_) return true;

  const uint32_t id = hit->second;
  const auto it = entries_.find(id);
  if (it == entries_.end() || it->second.state.effective_disabled()) return true;

  const auto comp_alive = alive_;
  const host::Rgba cur = it->second.state.normalized_value();
  const bool supports_alpha = it->second.state.supports_alpha;

  CHOOSECOLORW cc{};
  cc.lStructSize = sizeof(cc);
  cc.hwndOwner = parent_;
  cc.rgbResult = nv::win_child::to_colorref(cur);
  cc.lpCustColors = it->second.custom_colors.data();
  cc.Flags = CC_FULLOPEN | CC_RGBINIT;
  if (::ChooseColorW(&cc) != FALSE && comp_alive->load(std::memory_order_acquire) && host_ != nullptr) {
    const uint8_t r = GetRValue(cc.rgbResult);
    const uint8_t g = GetGValue(cc.rgbResult);
    const uint8_t b = GetBValue(cc.rgbResult);
    const uint8_t a = supports_alpha ? cur.a() : 0xFFu;
    const host::Rgba next = host::rgba_color(r, g, b, a);
    const uint32_t word = nv::color_picker::encode_color_payload(next, supports_alpha);
    const std::array<uint32_t, 6> words{word, 0u, 0u, 0u, 0u, 0u};
    (void)host_->dispatch_table_event(NV_TABLE_COLOR_PICKER_KEY, id, NV_COLOR_PICKER_EVENT_CHANGE, words);
    if (comp_alive->load(std::memory_order_acquire) && host_ != nullptr) {
      (void)host_->dispatch_table_event(NV_TABLE_COLOR_PICKER_KEY, id, NV_COLOR_PICKER_EVENT_COMMIT, words);
    }
  }
  return true;
}

bool WinColorPickerComponent::on_draw_item(const DRAWITEMSTRUCT* dis) noexcept {
  if (dis == nullptr || dis->hwndItem == nullptr || dis->hDC == nullptr) return false;
  const auto hit = by_hwnd_.find(dis->hwndItem);
  if (hit == by_hwnd_.end()) return false;
  const auto it = entries_.find(hit->second);
  if (it == entries_.end()) return false;

  const Entry& e = it->second;
  const float scale = (std::isfinite(e.scale) && e.scale > 0.0f) ? e.scale : 1.0f;
  const float w = static_cast<float>(dis->rcItem.right - dis->rcItem.left) / scale;
  const float h = static_cast<float>(dis->rcItem.bottom - dis->rcItem.top) / scale;
  const auto paint_entry = e.state.to_paint_entry();
  const auto geom = nv::color_picker::compute_color_picker_geometry(paint_entry, w, h);
  if (!geom) return true;

  HDC hdc = dis->hDC;
  const auto px = [&](float dip) noexcept { return static_cast<int>(std::lround(dip * scale)); };
  HBRUSH surf_br = ::CreateSolidBrush(nv::win_child::to_colorref(geom->surface_color));
  HPEN border_pen = ::CreatePen(PS_SOLID, (std::max)(1, px(geom->border_width)),
                                nv::win_child::to_colorref(geom->border_color));
  HGDIOBJ old_br = ::SelectObject(hdc, surf_br);
  HGDIOBJ old_pen = ::SelectObject(hdc, border_pen);
  const int rad = px(geom->radius) * 2;
  ::RoundRect(hdc, dis->rcItem.left, dis->rcItem.top, dis->rcItem.right, dis->rcItem.bottom, rad, rad);

  if (geom->swatch_w > 0.0f && geom->swatch_h > 0.0f) {
    RECT sr{dis->rcItem.left + px(geom->swatch_x), dis->rcItem.top + px(geom->swatch_y),
            dis->rcItem.left + px(geom->swatch_x + geom->swatch_w),
            dis->rcItem.top + px(geom->swatch_y + geom->swatch_h)};
    if (geom->draw_checkerboard) {
      HBRUSH lbr = ::CreateSolidBrush(nv::win_child::to_colorref(geom->checker_light));
      HBRUSH dbr = ::CreateSolidBrush(nv::win_child::to_colorref(geom->checker_dark));
      ::FillRect(hdc, &sr, lbr);
      const int tile = (std::max)(2, px(geom->checker_size));
      for (int y = sr.top, row = 0; y < sr.bottom; y += tile, ++row) {
        for (int x = sr.left, col = 0; x < sr.right; x += tile, ++col) {
          if (((row + col) & 1) == 1) {
            RECT cell{x, y, (std::min)(x + tile, static_cast<int>(sr.right)),
                      (std::min)(y + tile, static_cast<int>(sr.bottom))};
            ::FillRect(hdc, &cell, dbr);
          }
        }
      }
      ::DeleteObject(lbr);
      ::DeleteObject(dbr);
    }
    // Alpha-blend swatch over checkerboard light/surface color in GDI for crisp semi-transparent preview.
    const float alpha = static_cast<float>(geom->swatch_color.a()) / 255.0f;
    const auto blend = [&](uint8_t fg, uint8_t bg) noexcept {
      return static_cast<uint8_t>(std::lround(static_cast<float>(fg) * alpha + static_cast<float>(bg) * (1.0f - alpha)));
    };
    const host::Rgba shown_c =
        geom->draw_checkerboard
            ? host::rgba_color(blend(geom->swatch_color.r(), geom->checker_light.r()),
                               blend(geom->swatch_color.g(), geom->checker_light.g()),
                               blend(geom->swatch_color.b(), geom->checker_light.b()), 255u)
            : geom->swatch_color;
    HBRUSH sw_br = ::CreateSolidBrush(nv::win_child::to_colorref(shown_c));
    ::FillRect(hdc, &sr, sw_br);
    ::DeleteObject(sw_br);
  }

  if (geom->show_hex && geom->text_right > geom->text_left) {
    ::SetBkMode(hdc, TRANSPARENT);
    ::SetTextColor(hdc, nv::win_child::to_colorref(geom->text_color));
    HGDIOBJ old_font = e.font != nullptr ? ::SelectObject(hdc, e.font) : nullptr;
    RECT tr{dis->rcItem.left + px(geom->text_left), dis->rcItem.top, dis->rcItem.left + px(geom->text_right),
            dis->rcItem.bottom};
    const std::wstring whex = host::utf8_to_wstring_lossy(e.state.hex_string());
    const UINT align = e.state.rtl ? DT_RIGHT : DT_LEFT;
    ::DrawTextW(hdc, whex.c_str(), static_cast<int>(whex.size()), &tr,
                align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    if (old_font != nullptr) ::SelectObject(hdc, old_font);
  }

  ::SelectObject(hdc, old_br);
  ::SelectObject(hdc, old_pen);
  ::DeleteObject(surf_br);
  ::DeleteObject(border_pen);
  return true;
}

LRESULT CALLBACK WinColorPickerComponent::control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam,
                                                       UINT_PTR node_id, DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinColorPickerComponent*>(self_ptr);
  const auto comp_alive = self->alive_;
  return nv::win_child::handle_child_control_proc(
      hwnd, msg, wparam, lparam, node_id, &WinColorPickerComponent::control_proc, comp_alive, self->host_, self->on_tab_,
      self->window_user_, self->by_hwnd_, self->entries_, /*press_on_enter_space=*/false, &nv::win::map_win32_key);
}

}  // namespace nv::color_picker_windows

#endif  // defined(_WIN32)
