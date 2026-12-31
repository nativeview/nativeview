// Win32 native `EDIT` control, IME composition, DPI font scaling, clipping, and UIA actions for
// `WinTextInputComponent`.
#include "Internal.hpp"

#if defined(_WIN32)

#include <nv/windows/key_map.hpp>
#include <nv/windows/text_measurer.hpp>

#include <nv/host/utf16.hpp>
#include <nv/text_input/offsets.hpp>

#include <commctrl.h>
#include <imm.h>
#include <richedit.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::text_input_windows {

namespace {

using nv::text_input::ControlledAnswer;
using nv::text_input::TextInputSnapshot;
using nv::win::NvWinHost;
using nv::win::NvWinVisualTree;
using nv::win::PaintFrame;
using nv::win::Rect;
using nv::win::TextPaint;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewHandle;
using nv::win::WinNodeVisual;

std::string read_ime_string(HWND hwnd, DWORD index) {
  HIMC himc = ::ImmGetContext(hwnd);
  if (himc == nullptr) return {};
  const LONG bytes = ::ImmGetCompositionStringW(himc, index, nullptr, 0);
  std::string out;
  if (bytes > 0) {
    const size_t wchar_count = (static_cast<size_t>(bytes) + sizeof(wchar_t) - 1u) / sizeof(wchar_t);
    std::wstring buf(wchar_count, L'\0');
    const DWORD buf_bytes = static_cast<DWORD>(buf.size() * sizeof(wchar_t));
    const LONG got = ::ImmGetCompositionStringW(himc, index, buf.data(), buf_bytes);
    if (got > 0) {
      const size_t clamped = std::min<size_t>(static_cast<size_t>(got), buf.size() * sizeof(wchar_t));
      buf.resize(clamped / sizeof(wchar_t));
      out = host::wstring_to_utf8_or_empty(buf);
    }
  }
  ::ImmReleaseContext(hwnd, himc);
  return out;
}

COLORREF colorref(uint32_t rgba) noexcept {
  return RGB(rgba & 0xFFu, (rgba >> 8u) & 0xFFu, (rgba >> 16u) & 0xFFu);
}

struct Busy {
  bool& flag;
  bool prev;
  explicit Busy(bool& f) noexcept : flag(f), prev(std::exchange(f, true)) {}
  ~Busy() { flag = prev; }
};

}  // namespace

std::wstring to_control_text(std::string_view utf8) {
  const std::wstring w = host::utf8_to_wstring_lossy(utf8);
  std::wstring out;
  out.reserve(w.size());
  for (size_t i = 0u; i < w.size(); ++i) {
    if (w[i] == L'\n' && (i == 0u || w[i - 1u] != L'\r')) out += L'\r';
    out += w[i];
  }
  return out;
}

std::string read_control_text_win32(HWND control) {
  const int len = ::GetWindowTextLengthW(control);
  std::wstring w(static_cast<size_t>(std::max(0, len)) + 1u, L'\0');
  w.resize(static_cast<size_t>(std::max(0, ::GetWindowTextW(control, w.data(), len + 1))));
  normalize_win32_newlines_to_lf(w);
  return host::wstring_to_utf8_or_empty(w);
}

bool WinTextInputComponent::focus(WinNativeSyncContext&, WinNativeViewHandle& handle) {
  return nv::win_child::focus_hwnd(handle.hwnd);
}

bool WinTextInputComponent::is_composing(const WinNativeViewHandle& handle) const noexcept {
  const HWND hwnd = static_cast<HWND>(handle.hwnd);
  if (hwnd == nullptr) return false;
  const uint32_t id = node_of(hwnd);
  if (id == 0u) return false;
  const auto it = fields_.find(id);
  return it != fields_.end() && it->second.composing;
}

void WinTextInputComponent::clear() noexcept {
  const Busy busy(busy_);
  for (auto& [id, f] : fields_) destroy_hwnd(f);
  spans_cache_.clear();
  by_hwnd_.clear();
  fields_.clear();
}

HWND WinTextInputComponent::hwnd_for(uint32_t node_id) const noexcept {
  const auto it = fields_.find(node_id);
  return it != fields_.end() ? it->second.hwnd : nullptr;
}

void WinTextInputComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) {
  host_ = ctx.host;
  parent_ = static_cast<HWND>(ctx.parent_hwnd);
  on_tab_ = ctx.on_tab;
  window_user_ = ctx.window_user;
  if (host_ == nullptr || parent_ == nullptr) return;
  const float safe_scale =
      (std::isfinite(ctx.scale) && ctx.scale > 0.0f) ? std::clamp(ctx.scale, 0.25f, 16.0f) : 1.0f;
  struct PendingRect { uint32_t id; bool is_explicit; uint32_t scheduled_gen; };
  std::vector<PendingRect> pending_rects;
  {
    const Busy busy(busy_);
    for (auto it = fields_.begin(); it != fields_.end();) {
      if (tree.find(it->first) == nullptr) { destroy_hwnd(it->second); it = fields_.erase(it); } else { ++it; }
    }
    for (auto& [id, f] : fields_) {
      const WinNodeVisual* v = tree.find(id);
      if (v == nullptr) continue;
      const bool multiline = f.snap.effective_multiline();
      const bool secure = f.snap.effective_secure();
      const bool wants_rich = !secure && f.snap.spans_res != 0u && ensure_richedit_loaded();
      bool restore_focus = false;
      std::optional<nv::text_input::TextSelection> carried_selection;
      if (f.hwnd != nullptr && (f.multiline != multiline || f.secure != secure || (!f.is_rich && wants_rich))) {
        restore_focus = (::GetFocus() == f.hwnd);
        carried_selection = read_control_selection(f, read_control_text_win32(f.hwnd));
        destroy_hwnd(f);
        tree.set_native_view_handle(id, WinNativeViewHandle{nullptr});
      }
      const auto frame = tree.frame_of(id);
      if (!frame) continue;
      if (f.hwnd == nullptr) create_hwnd(id, f, multiline, secure, wants_rich);
      if (f.hwnd != nullptr) {
        tree.set_native_view_handle(id, WinNativeViewHandle{f.hwnd});
        const uint32_t prev_gen = f.selection.last_selection_gen();
        f.last_scale = safe_scale;
        const bool wants_rect = f.snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_RECT);
        if (!wants_rect && f.listens_selection_rect) f.selection_rect.on_unsubscribed();
        f.listens_selection_rect = wants_rect;
        update_hwnd(id, f, *v, *frame, safe_scale);
        if (carried_selection) nv::text_input::restore_selection(f.selection, prev_gen, *carried_selection, selection_io(f));
        if (restore_focus) ::SetFocus(f.hwnd);
        if (f.selection_rect.has_pending_query(f.snap.rect_query_gen)) pending_rects.push_back({id, true, f.snap.rect_query_gen});
        if (wants_rect && (::GetFocus() == f.hwnd)) pending_rects.push_back({id, false, 0u});
      }
    }
  }
  if (!pending_rects.empty()) {
    const auto comp_alive = alive_, host_alive = host_->alive_token();
    for (const PendingRect& p : pending_rects) {
      if (!comp_alive->load(std::memory_order_acquire) || !host_alive->load(std::memory_order_acquire)) break;
      if (const auto it = fields_.find(p.id); it != fields_.end() && it->second.hwnd != nullptr && ::IsWindow(it->second.hwnd)) {
        Field& cur = it->second;
        if (p.is_explicit) {
          if (p.scheduled_gen == cur.snap.rect_query_gen && cur.selection_rect.has_pending_query(p.scheduled_gen)) {
            maybe_emit_selection_rect(p.id, cur.hwnd, cur.snap.rect_query_start, cur.snap.rect_query_end, p.scheduled_gen);
          }
        } else if (cur.listens_selection_rect && (::GetFocus() == cur.hwnd)) {
          maybe_emit_selection_rect(p.id, cur.hwnd, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
        }
      }
    }
  }
}

void WinTextInputComponent::detach_native_children() noexcept {
  const Busy busy(busy_);
  for (auto& [id, f] : fields_) destroy_hwnd(f);
  by_hwnd_.clear();
  parent_ = nullptr;
  on_tab_ = nullptr;
  window_user_ = nullptr;
}

bool WinTextInputComponent::handle_parent_message(WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                                                  intptr_t lparam, intptr_t* out_result) {
  host_ = ctx.host;
  if (msg == WM_COMMAND) {
    if (on_command(static_cast<WPARAM>(wparam), static_cast<LPARAM>(lparam))) {
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
    return false;
  }
  if (msg == WM_NOTIFY) {
    if (on_notify(static_cast<LPARAM>(lparam))) {
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
    return false;
  }
  if (msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORSTATIC) {
    if (HBRUSH br = on_ctl_color(reinterpret_cast<HDC>(wparam), reinterpret_cast<HWND>(lparam))) {
      if (out_result != nullptr) *out_result = reinterpret_cast<intptr_t>(br);
      return true;
    }
    return false;
  }
  return false;
}

void WinTextInputComponent::destroy_hwnd(Field& f) noexcept {
  const HWND hwnd = std::exchange(f.hwnd, nullptr);
  if (hwnd != nullptr) {
    by_hwnd_.erase(hwnd);
    ::DestroyWindow(hwnd);
  }
  if (f.font != nullptr) {
    ::DeleteObject(f.font);
    f.font = nullptr;
  }
  if (f.background != nullptr) {
    ::DeleteObject(f.background);
    f.background = nullptr;
  }
  f.font_key = FontKey{};
  f.resolved_family.clear();
  f.placeholder.clear();
  f.placeholder_color_rgba.reset();
  f.spans.clear();
  f.props_synced = false;
  f.is_rich = false;
  f.placement.reset();
  // A new control starts empty: the next sync writes the app's value into it.
  f.control = nv::text_input::ControlledText{};
}

uint32_t WinTextInputComponent::node_of(HWND control) const noexcept {
  const auto it = by_hwnd_.find(control);
  return it != by_hwnd_.end() ? it->second : 0u;
}

void WinTextInputComponent::create_hwnd(uint32_t node_id, Field& f, bool multiline, bool secure, bool wants_rich) {
  const DWORD style = WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS |
                      (multiline ? ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN | WS_VSCROLL : ES_AUTOHSCROLL) |
                      (secure && !multiline ? ES_PASSWORD : 0);
  const wchar_t* cls = wants_rich ? L"RICHEDIT50W" : L"EDIT";
  f.hwnd = ::CreateWindowExW(0, cls, L"", style, 0, 0, 0, 0, parent_,
                             reinterpret_cast<HMENU>(static_cast<UINT_PTR>(next_control_id_++)),
                             ::GetModuleHandleW(nullptr), nullptr);
  if (f.hwnd == nullptr && wants_rich) {
    wants_rich = false;
    f.hwnd = ::CreateWindowExW(0, L"EDIT", L"", style, 0, 0, 0, 0, parent_,
                               reinterpret_cast<HMENU>(static_cast<UINT_PTR>(next_control_id_++)),
                               ::GetModuleHandleW(nullptr), nullptr);
  }
  if (f.hwnd == nullptr) return;
  f.multiline = multiline;
  f.secure = secure;
  f.is_rich = wants_rich;
  if (f.is_rich) configure_richedit_hwnd(f.hwnd, ::GetSysColor(COLOR_WINDOW));
  by_hwnd_[f.hwnd] = node_id;
  ::SetWindowSubclass(f.hwnd, &WinTextInputComponent::control_proc, node_id, reinterpret_cast<DWORD_PTR>(this));
}

void WinTextInputComponent::update_hwnd(uint32_t node_id, Field& f, const WinNodeVisual& v, const PaintFrame& frame,
                                        float scale) {
  bool text_written = false;
  if (!f.composing &&
      f.control.app_published_with_gen_lazy(f.snap.value, f.snap.value_gen,
                                            [hwnd = f.hwnd] { return read_control_text_win32(hwnd); })) {
    const auto write = f.control.host_write();
    ::SetWindowTextW(f.hwnd, to_control_text(f.snap.value).c_str());
    text_written = true;
  }
  nv::text_input::sync_controlled_selection(
      f.selection, nv::text_input::SelectionRequest{f.snap.selection_gen, {f.snap.selection_start, f.snap.selection_end}},
      f.composing, text_written, selection_io(f));
  const bool ph_changed = f.placeholder != f.snap.placeholder || f.placeholder_color_rgba != f.snap.placeholder_color_rgba;
  if (ph_changed) {
    f.placeholder = f.snap.placeholder;
    f.placeholder_color_rgba = f.snap.placeholder_color_rgba;
    if (f.placeholder_color_rgba.has_value()) {
      const uint32_t c = *f.placeholder_color_rgba;
      f.placeholder_color = RGB(c & 0xFFu, (c >> 8u) & 0xFFu, (c >> 16u) & 0xFFu);
    } else {
      f.placeholder_color = RGB(128, 128, 128);
    }
    if (!f.is_rich && !f.multiline) {
      const std::wstring cue = f.placeholder_color_rgba.has_value() ? L"" : host::utf8_to_wstring_lossy(f.placeholder);
      ::SendMessageW(f.hwnd, EM_SETCUEBANNER, TRUE, reinterpret_cast<LPARAM>(cue.c_str()));
    }
    ::InvalidateRect(f.hwnd, nullptr, FALSE);
  }
  constexpr uint32_t kEditMax = 0x7FFFFFFEu;
  const uint32_t limit = f.snap.max_length == 0u ? kEditMax : std::min(f.snap.max_length, kEditMax);
  const bool enabled = !v.interaction.disabled;
  if (!f.props_synced || f.limit_sent != limit) {
    if (f.is_rich) ::SendMessageW(f.hwnd, EM_EXLIMITTEXT, 0, static_cast<LPARAM>(limit));
    else ::SendMessageW(f.hwnd, EM_SETLIMITTEXT, static_cast<WPARAM>(limit), 0);
    f.limit_sent = limit;
  }
  if (!f.props_synced || f.read_only_sent != f.snap.read_only) {
    ::SendMessageW(f.hwnd, EM_SETREADONLY, f.snap.read_only ? TRUE : FALSE, 0);
    f.read_only_sent = f.snap.read_only;
  }
  if (!f.props_synced || f.enabled_sent != enabled) {
    ::EnableWindow(f.hwnd, enabled ? TRUE : FALSE);
    f.enabled_sent = enabled;
  }
  f.props_synced = true;

  const TextPaint& t = v.text_style;
  const float safe_font_size = (std::isfinite(t.font_size) && t.font_size > 0.0f) ? t.font_size : 14.0f;
  const LONG height = -std::clamp<LONG>(nv::win_child::dip_to_px(safe_font_size, scale), 1, 4096);
  const bool font_same = f.font_key.valid && f.font_key.height == height && f.font_key.weight == t.font_weight &&
                         f.font_key.style == t.font_style && f.font_key.decoration == t.text_decoration &&
                         f.font_key.family == t.font_family;
  bool restyled = false;
  if (!font_same) {
    const std::wstring family = host_->text_measurer().resolve_family(t.font_family);
    HFONT font = ::CreateFontW(height, 0, 0, 0, std::clamp<int>(t.font_weight, 1, 1000),
                               t.font_style != NV_FONT_STYLE_NORMAL ? TRUE : FALSE,
                               (t.text_decoration & NV_TEXT_DECORATION_UNDERLINE) != 0u ? TRUE : FALSE,
                               (t.text_decoration & NV_TEXT_DECORATION_LINE_THROUGH) != 0u ? TRUE : FALSE,
                               DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                               DEFAULT_PITCH | FF_DONTCARE, family.c_str());
    if (font != nullptr) {
      ::SendMessageW(f.hwnd, WM_SETFONT, reinterpret_cast<WPARAM>(font), TRUE);
      if (f.font != nullptr) ::DeleteObject(f.font);
      f.font = font;
      f.resolved_family = family;
      f.font_key = FontKey{t.font_family, height, t.font_weight, t.font_style, t.text_decoration, true};
      restyled = true;
    }
  }
  const COLORREF fg = colorref(t.color);
  const COLORREF bg = (v.visual.background >> 24u) != 0u ? colorref(v.visual.background) : ::GetSysColor(COLOR_WINDOW);
  if (f.background == nullptr || bg != f.background_color || fg != f.text_color) {
    if (f.background != nullptr) ::DeleteObject(f.background);
    f.background = ::CreateSolidBrush(bg);
    f.background_color = bg;
    f.text_color = fg;
    if (f.is_rich) ::SendMessageW(f.hwnd, EM_SETBKGNDCOLOR, 0, static_cast<LPARAM>(bg));
    restyled = true;
  }
  if (f.is_rich && !f.composing && (f.snap.spans_res != 0u || f.spans.active || text_written || restyled)) {
    sync_field_spans(node_id, f, text_written || restyled);
  } else if (restyled) {
    ::InvalidateRect(f.hwnd, nullptr, TRUE);
  }
  const Rect& r = frame.rect;
  const Rect shown = frame.clipped ? r.intersect(frame.clip) : r;
  nv::win_child::place_hwnd(f.hwnd, f.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(),
                            shown.bottom(), shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
}

void WinTextInputComponent::sync_field_spans(uint32_t node_id, Field& f, bool force_apply) {
  if (!f.is_rich || f.hwnd == nullptr || f.composing) return;
  if (!force_apply && f.snap.spans_res == 0u && !f.spans.active) return;
  const std::string displayed = read_control_text_win32(f.hwnd);
  const bool use_raw_crlf = nv::text_input::equals_crlf_normalized(f.snap.value, displayed);
  const std::string_view source = use_raw_crlf ? std::string_view(f.snap.value) : std::string_view(displayed);
  const bool spans_changed =
      sync_win_spans(f.secure, f.snap.spans_res, spans_cache_.find(node_id), source, f.spans, use_raw_crlf);
  if (spans_changed || force_apply) {
    const auto write = f.control.host_write();
    const uint16_t weight = f.font_key.valid ? f.font_key.weight : 400u;
    const uint8_t style = f.font_key.valid ? f.font_key.style : NV_FONT_STYLE_NORMAL;
    const uint8_t decor = f.font_key.valid ? f.font_key.decoration : 0u;
    apply_richedit_spans(f.hwnd, f.text_color, f.resolved_family, weight, style, decor, f.spans.ranges);
  }
}

void WinTextInputComponent::flush_controlled_change(uint32_t id, HWND control) {
  if (host_ == nullptr) return;
  const auto it = fields_.find(id);
  if (it == fields_.end() || it->second.control.writing()) return;
  Field& f = it->second;
  const std::string current = read_control_text_win32(control);
  NvWinHost* const host = host_;
  const auto host_alive = host->alive_token();
  const auto comp_alive = alive_;
  (void)nv::text_input::dispatch_controlled_edit<Field>(
      f, f.control, f.selection, current, read_control_selection(f, current),
      [host, id](std::string_view sent, const std::array<uint32_t, 6>& payload) {
        return host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_CHANGE, sent, 0u,
                                               payload);
      },
      [this, id, host, host_alive, comp_alive]() -> ControlledAnswer<Field> {
        if (!comp_alive->load(std::memory_order_acquire) || !host_alive->load(std::memory_order_acquire) ||
            host->is_paired()) {
          return {};
        }
        const auto cur = fields_.find(id);
        if (cur == fields_.end() || cur->second.hwnd == nullptr) return {};
        return {&cur->second, &cur->second.control, &cur->second.selection, cur->second.snap.value};
      },
      [](Field& field, std::string_view value) {
        ::SetWindowTextW(field.hwnd, to_control_text(value).c_str());
        const int end = ::GetWindowTextLengthW(field.hwnd);
        ::SendMessageW(field.hwnd, EM_SETSEL, static_cast<WPARAM>(end), static_cast<LPARAM>(end));
      },
      [this](Field& field) { return selection_io(field); });
  if (comp_alive->load(std::memory_order_acquire) && host_alive->load(std::memory_order_acquire)) emit_live_selection_rect(id, control);
}

bool WinTextInputComponent::on_command(WPARAM wparam, LPARAM lparam) {
  const auto control = reinterpret_cast<HWND>(lparam);
  const uint32_t id = control != nullptr ? node_of(control) : 0u;
  if (id == 0u || host_ == nullptr) return false;
  if (busy_) return true;
  const auto host_alive = host_->alive_token();
  const auto comp_alive = alive_;
  Field& f = fields_.at(id);
  switch (HIWORD(wparam)) {
    case EN_CHANGE:
      if (f.control.writing()) return true;
      if (f.composing) {
        f.pending_change_after_compose = true;
        return true;
      }
      flush_controlled_change(id, control);
      return true;
    case EN_SETFOCUS:
      (void)host_->dispatch_focus(id, true);
      if (comp_alive->load(std::memory_order_acquire) && host_alive->load(std::memory_order_acquire)) emit_live_selection_rect(id, control);
      return true;
    case EN_KILLFOCUS: {
      if (f.composing) {
        f.composing = false;
        const bool pending = std::exchange(f.pending_change_after_compose, false);
        if (!pending) composition_cancelled(f);
        (void)host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id,
                                               NV_TEXT_INPUT_EVENT_COMPOSITION_END, {});
        const auto node_alive = [&] {
          return comp_alive->load(std::memory_order_acquire) && host_alive->load(std::memory_order_acquire) &&
                 host_ != nullptr && fields_.find(id) != fields_.end();
        };
        if (!node_alive()) return true;
        if (pending) flush_controlled_change(id, control);  // the text the composition left behind
        if (!node_alive()) return true;
        sync_field_spans(id, fields_.at(id));
      }
      (void)host_->dispatch_focus(id, false);
      return true;
    }
    default: return false;
  }
}

HBRUSH WinTextInputComponent::on_ctl_color(HDC dc, HWND control) {
  const uint32_t id = node_of(control);
  if (id == 0u) return nullptr;
  const Field& f = fields_.at(id);
  ::SetTextColor(dc, f.text_color);
  ::SetBkColor(dc, f.background_color);
  return f.background;
}

LRESULT CALLBACK WinTextInputComponent::control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam,
                                                     UINT_PTR node_id, DWORD_PTR self_ptr) {
  auto* self = reinterpret_cast<WinTextInputComponent*>(self_ptr);
  const auto id = static_cast<uint32_t>(node_id);
  const auto comp_alive = self->alive_;
  const auto host_alive = self->host_ != nullptr ? self->host_->alive_token() : nullptr;
  const auto live = [&] {
    return comp_alive->load(std::memory_order_acquire) &&
           (host_alive == nullptr || host_alive->load(std::memory_order_acquire)) && self->host_ != nullptr;
  };
  const auto node_alive = [&] {
    return live() && self->fields_.find(id) != self->fields_.end() && ::IsWindow(hwnd);
  };
  const auto it = self->fields_.find(id);
  const bool single_line = it != self->fields_.end() && !it->second.multiline;
  switch (msg) {
    case WM_IME_STARTCOMPOSITION:
      if (it != self->fields_.end()) it->second.suppress_char_scan_code = 0u;
      if (it != self->fields_.end() && self->host_ != nullptr) {
        it->second.composing = true;
        it->second.pending_change_after_compose = false;
        (void)self->host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_START, {});
        if (!node_alive()) return 0;
      }
      break;
    case WM_IME_COMPOSITION:
      if (it != self->fields_.end()) it->second.suppress_char_scan_code = 0u;
      if (it != self->fields_.end() && self->host_ != nullptr) {
        if ((lparam & GCS_COMPSTR) != 0) {
          it->second.composing = true;
          const std::string preedit = read_ime_string(hwnd, GCS_COMPSTR);
          (void)self->host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id,
                                                       NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, preedit);
          if (!node_alive()) return 0;
          self->emit_live_selection_rect(id, hwnd);
        }
        if ((lparam & GCS_RESULTSTR) != 0) {
          const std::string committed = read_ime_string(hwnd, GCS_RESULTSTR);
          const LRESULT res = ::DefSubclassProc(hwnd, msg, wparam, lparam);
          if (!node_alive()) return res;
          if (const auto cur = self->fields_.find(id); cur != self->fields_.end()) {
            const bool was_composing = std::exchange(cur->second.composing, false);
            const bool pending = std::exchange(cur->second.pending_change_after_compose, false);
            if (!pending && committed.empty()) self->composition_cancelled(cur->second);
            if (was_composing) {
              (void)self->host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_END, committed);
              if (!node_alive()) return res;
            }
            if (pending || !committed.empty()) self->flush_controlled_change(id, hwnd);
            if (node_alive()) if (const auto cur2 = self->fields_.find(id); cur2 != self->fields_.end()) self->sync_field_spans(id, cur2->second);
          }
          return res;
        }
      }
      break;
    case WM_IME_ENDCOMPOSITION: {
      const LRESULT res = ::DefSubclassProc(hwnd, msg, wparam, lparam);
      if (!node_alive()) return res;
      if (const auto cur = self->fields_.find(id); cur != self->fields_.end() && cur->second.composing) {
        cur->second.composing = false;
        const bool pending = std::exchange(cur->second.pending_change_after_compose, false);
        if (!pending) self->composition_cancelled(cur->second);
        (void)self->host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_END, {});
        if (node_alive() && pending) self->flush_controlled_change(id, hwnd);
        if (node_alive()) if (const auto cur2 = self->fields_.find(id); cur2 != self->fields_.end()) self->sync_field_spans(id, cur2->second);
      }
      return res;
    }
    case WM_KEYDOWN:
    case WM_SYSKEYDOWN: {
      if (self->host_ != nullptr) {
        const nv::win::MappedWinKey mk = nv::win::map_win32_key(wparam, lparam, true);
        const bool composing = it != self->fields_.end() && it->second.composing;
        if (it != self->fields_.end()) it->second.suppress_char_scan_code = 0u;
        const uint32_t flags = mk.flags | (composing ? NV_EVENT_FLAG_COMPOSING : 0u);
        const bool no_cmd = (flags & (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u;
        uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
        (void)self->host_->dispatch_key_ex(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, flags, mk.key_code, &disp);
        if (!node_alive()) return 0;
        if (!composing && nv::host::key_default_prevented(disp)) {
          const uint16_t sc = static_cast<uint16_t>((lparam >> 16) & 0xFFu);
          if (sc != 0u && wparam != VK_SHIFT && wparam != VK_CONTROL && wparam != VK_MENU && wparam != VK_LWIN && wparam != VK_RWIN) {
            if (const auto cur = self->fields_.find(id); cur != self->fields_.end()) cur->second.suppress_char_scan_code = sc;
          }
          return 0;
        }
        if (wparam == VK_TAB && no_cmd && !composing && self->on_tab_ != nullptr) { self->on_tab_(self->window_user_, (flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u); return 0; }
        if (wparam == VK_RETURN && single_line && !composing) {
          (void)self->host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SUBMIT, read_control_text_win32(hwnd));
          if (node_alive()) if (const auto cur = self->fields_.find(id); cur != self->fields_.end() && cur->second.snap.blur_on_submit && ::GetFocus() == hwnd) ::SetFocus(self->parent_ != nullptr ? self->parent_ : ::GetParent(hwnd));
          return 0;
        }
      }
      if (const auto cur = self->fields_.find(id); cur != self->fields_.end() && !cur->second.is_rich) {
        const LRESULT res = ::DefSubclassProc(hwnd, msg, wparam, lparam);
        if (node_alive()) self->maybe_emit_selection_change(id, hwnd);
        return res;
      }
      break;
    }
    case WM_KILLFOCUS:
      if (it != self->fields_.end()) it->second.suppress_char_scan_code = 0u;
      break;
    case WM_VSCROLL: case WM_HSCROLL: case WM_MOUSEWHEEL: case WM_MOUSEHWHEEL: {
      const LRESULT res = ::DefSubclassProc(hwnd, msg, wparam, lparam);
      if (node_alive()) self->maybe_emit_selection_rect(id, hwnd, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
      return res;
    }
    case WM_LBUTTONDOWN:
    case WM_LBUTTONUP:
    case WM_LBUTTONDBLCLK:
    case WM_MOUSEMOVE:
      if (msg != WM_MOUSEMOVE || (wparam & MK_LBUTTON) != 0) {
        if (it != self->fields_.end() && !it->second.is_rich) {
          const LRESULT res = ::DefSubclassProc(hwnd, msg, wparam, lparam);
          if (node_alive()) self->maybe_emit_selection_change(id, hwnd);
          return res;
        }
      }
      break;
    case WM_KEYUP:
    case WM_SYSKEYUP:
      if (self->host_ != nullptr) {
        const nv::win::MappedWinKey mk = nv::win::map_win32_key(wparam, lparam, false);
        const bool composing = it != self->fields_.end() && it->second.composing;
        const uint32_t flags = mk.flags | (composing ? NV_EVENT_FLAG_COMPOSING : 0u);
        (void)self->host_->dispatch_key(id, NV_INTERACTION_EVENT_KEY_UP, mk.key, mk.code, flags, mk.key_code);
        if (!node_alive()) return 0;
      }
      break;
    case WM_CHAR:
    case WM_SYSCHAR:
      if (it != self->fields_.end() && it->second.suppress_char_scan_code != 0u) {
        const uint16_t sc = static_cast<uint16_t>((lparam >> 16) & 0xFFu);
        if (sc == it->second.suppress_char_scan_code) {
          // Keep armed across UTF-16 high surrogate so the paired low surrogate is also dropped.
          if (!(wparam >= 0xD800 && wparam <= 0xDBFF)) it->second.suppress_char_scan_code = 0u;
          return 0;
        }
        it->second.suppress_char_scan_code = 0u;
      }
      if (msg == WM_SYSCHAR) break;
      if (wparam == L'\r' && single_line) return 0;
      if (wparam == L'\t' && self->on_tab_ != nullptr &&
          ((::GetKeyState(VK_CONTROL) | ::GetKeyState(VK_MENU) | ::GetKeyState(VK_LWIN) | ::GetKeyState(VK_RWIN)) &
           0x8000) == 0) {
        return 0;
      }
      break;
    case WM_PAINT: {
      const LRESULT res = ::DefSubclassProc(hwnd, msg, wparam, lparam);
      if (it != self->fields_.end()) {
        const Field& f = it->second;
        const bool custom_cue = f.is_rich || f.multiline || f.placeholder_color_rgba.has_value();
        if (custom_cue && !f.placeholder.empty() && ::GetWindowTextLengthW(hwnd) == 0) {
          if (HDC dc = ::GetDC(hwnd); dc != nullptr) {
            RECT rc{};
            ::SendMessageW(hwnd, EM_GETRECT, 0, reinterpret_cast<LPARAM>(&rc));
            if (rc.right <= rc.left || rc.bottom <= rc.top) ::GetClientRect(hwnd, &rc);
            HGDIOBJ old_font = f.font != nullptr ? ::SelectObject(dc, f.font) : nullptr;
            ::SetBkMode(dc, TRANSPARENT);
            ::SetTextColor(dc, f.placeholder_color);
            const std::wstring cue = host::utf8_to_wstring_lossy(f.placeholder);
            const UINT fmt = DT_LEFT | DT_TOP | DT_NOPREFIX | (f.multiline ? DT_WORDBREAK : (DT_SINGLELINE | DT_END_ELLIPSIS));
            ::DrawTextW(dc, cue.c_str(), -1, &rc, fmt);
            if (old_font != nullptr) ::SelectObject(dc, old_font);
            ::ReleaseDC(hwnd, dc);
          }
        }
      }
      return res;
    }
    case WM_NCDESTROY: ::RemoveWindowSubclass(hwnd, &WinTextInputComponent::control_proc, node_id); break;
    default: break;
  }
  return ::DefSubclassProc(hwnd, msg, wparam, lparam);
}

}  // namespace nv::text_input_windows

#endif  // defined(_WIN32)
