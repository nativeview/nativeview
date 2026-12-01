// `NveWinHostWindow` UI Automation bridge: scene sync and queued UIA action execution.
#include "NveWinHostWindow.hpp"
#include "NveWinTextOffsets.hpp"

#include <nve/host/urls.hpp>
#include <nve_a11y_win.h>

#include <utility>

extern "C" {

static int nve_win_scene_resource_lookup(void* ctx, uint32_t resource_id, uint64_t expected_kind,
                                         const uint8_t** out_ptr, size_t* out_len) {
  if (ctx == nullptr || out_ptr == nullptr || out_len == nullptr || resource_id == 0u) return 0;
  const auto* guard = static_cast<const nve::host::RuntimeSceneGuard*>(ctx);
  const auto res = guard->resource(resource_id);
  if (!res || res->kind.value != expected_kind) return 0;
  *out_ptr = res->bytes.data();
  *out_len = res->bytes.size();
  return 1;
}

}  // extern "C"

namespace nve::win {

void NveWinHostWindow::sync_a11y_with_guard(const host::RuntimeSceneGuard& guard) {
  if (a11y_ == nullptr || !nve_a11y_win_is_active(a11y_)) return;
  (void)nve_a11y_win_sync_scene(a11y_, &guard.raw(), &nve_win_scene_resource_lookup,
                                const_cast<host::RuntimeSceneGuard*>(&guard), host_->focused_node(),
                                effective_dpi_scale(), options_.title.c_str());
}

void NveWinHostWindow::sync_a11y_now() {
  if (a11y_ == nullptr || host_ == nullptr || !nve_a11y_win_is_active(a11y_)) return;
  auto guard = host_->session().runtime().acquire_scene();
  if (guard) sync_a11y_with_guard(*guard);
}

void NveWinHostWindow::destroy_a11y() noexcept {
  NveA11yWinHandle* h = std::exchange(a11y_, nullptr);
  if (h != nullptr) nve_a11y_win_destroy(h);
  std::lock_guard<std::mutex> lock(a11y_mu_);
  a11y_actions_.clear();
}

void NveWinHostWindow::enqueue_a11y_action(const NveA11yWinAction& action) {
  QueuedA11yAction q;
  q.node_id = action.node_id;
  q.kind = action.kind;
  q.x = action.x;
  q.y = action.y;
  q.numeric_value = action.numeric_value;
  q.anchor_char = action.anchor_char;
  q.focus_char = action.focus_char;
  if (action.text_ptr != nullptr && action.text_len > 0u) {
    q.text.assign(reinterpret_cast<const char*>(action.text_ptr), action.text_len);
  }
  // Always enqueue + post to the UI thread: `ActionBridge::dispatch` holds its callback-teardown
  // lock, so executing synchronously here could self-deadlock on window destruction or re-enter UIA.
  {
    std::lock_guard<std::mutex> lock(a11y_mu_);
    a11y_actions_.push_back(std::move(q));
  }
  if (HWND target = wake_hwnd_.load(std::memory_order_acquire); target != nullptr) {
    (void)::PostMessageW(target, WM_APP_A11Y_ACTION, 0, 0);
  }
}

void NveWinHostWindow::execute_a11y_action(const QueuedA11yAction& action) {
  const auto alive = alive_;
  if (host_ == nullptr || action.node_id == 0u) return;
  const uint32_t id = action.node_id;
  const WinNodeVisual* v = host_->visual_tree().find(id);
  if (v == nullptr) return;
  const bool disabled = host_->is_node_disabled(id);
  const auto dispatch_target_key = [&](std::string_view key, uint32_t vk) {
    if (disabled) return;
    if (host_->focused_node() != id) {
      (void)host_->set_focused_node(id);
      if (!alive->load(std::memory_order_acquire)) return;
    }
    (void)host_->dispatch_key(id, NVE_INTERACTION_EVENT_KEY_DOWN, key, key, 0u, vk);
  };
  switch (action.kind) {
    case NVE_A11Y_WIN_ACTION_CLICK:
    case NVE_A11Y_WIN_ACTION_EXPAND:
    case NVE_A11Y_WIN_ACTION_COLLAPSE:
      if (disabled) break;
      if (action.kind == NVE_A11Y_WIN_ACTION_CLICK && !v->wants(NVE_INTERACTION_EVENT_PRESS) &&
          host::openable_link(v->href)) {
        open_link(v->href);
      } else {
        (void)host_->simulate_press(id, v->local.width * 0.5f, v->local.height * 0.5f);
      }
      break;
    case NVE_A11Y_WIN_ACTION_FOCUS:
      if (disabled) break;
      (void)host_->set_focused_node(id);
      if (!alive->load(std::memory_order_acquire)) return;
      sync_native_focus(host_->focused_node());
      if (!alive->load(std::memory_order_acquire)) return;
      sync_a11y_now();
      break;
    case NVE_A11Y_WIN_ACTION_BLUR:
      if (host_->focused_node() == id) {
        (void)host_->set_focused_node(0u);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_native_focus(0u);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_a11y_now();
      }
      break;
    case NVE_A11Y_WIN_ACTION_SET_VALUE:
      if (disabled || (v->kind == host::NodeKind::TextInput && v->input.read_only)) break;
      (void)host_->dispatch_text_change(id, (v->kind == host::NodeKind::TextInput && !v->input.multiline)
                                                ? sanitize_single_line(action.text)
                                                : action.text);
      break;
    case NVE_A11Y_WIN_ACTION_SET_NUMERIC_VALUE:
      if (!disabled) {
        if (const std::string formatted = format_numeric_value(action.numeric_value); !formatted.empty()) {
          (void)host_->dispatch_text_change(id, formatted);
        }
      }
      break;
    case NVE_A11Y_WIN_ACTION_REPLACE_SELECTED_TEXT: {
      if (disabled || v->kind != host::NodeKind::TextInput || v->input.read_only) break;
      const bool multiline = v->input.multiline;
      const std::string replacement = multiline ? action.text : sanitize_single_line(action.text);
      const std::wstring wcur = host::utf8_to_wstring_lossy(v->input.value);
      size_t lo = wcur.size(), hi = wcur.size();
      if (HWND edit = inputs_.control_for_node(id); edit != nullptr && ::IsWindow(edit)) {
        DWORD s0 = 0u, s1 = 0u;
        ::SendMessageW(edit, EM_GETSEL, reinterpret_cast<WPARAM>(&s0), reinterpret_cast<LPARAM>(&s1));
        const size_t raw_lo = std::min(s0, s1), raw_hi = std::max(s0, s1);
        lo = std::min(multiline ? lf_utf16_offset_from_crlf(v->input.value, raw_lo) : raw_lo, wcur.size());
        hi = std::min(multiline ? lf_utf16_offset_from_crlf(v->input.value, raw_hi) : raw_hi, wcur.size());
      }
      std::wstring wnext;
      wnext.append(wcur.data(), lo);
      wnext.append(host::utf8_to_wstring_lossy(replacement));
      wnext.append(wcur.data() + hi, wcur.size() - hi);
      if (host_->focused_node() != id) {
        (void)host_->set_focused_node(id);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_native_focus(host_->focused_node());
        if (!alive->load(std::memory_order_acquire)) return;
      }
      (void)host_->dispatch_text_change(id, host::wstring_to_utf8_or_empty(wnext));
      break;
    }
    case NVE_A11Y_WIN_ACTION_SET_TEXT_SELECTION: {
      if (disabled || v->kind != host::NodeKind::TextInput) break;
      const size_t a16_lf = utf16_offset_for_char_index(v->input.value, action.anchor_char);
      const size_t f16_lf = utf16_offset_for_char_index(v->input.value, action.focus_char);
      const size_t a16 = v->input.multiline ? crlf_utf16_offset_from_lf(v->input.value, a16_lf) : a16_lf;
      const size_t f16 = v->input.multiline ? crlf_utf16_offset_from_lf(v->input.value, f16_lf) : f16_lf;
      if (host_->focused_node() != id) {
        (void)host_->set_focused_node(id);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_native_focus(host_->focused_node());
        if (!alive->load(std::memory_order_acquire)) return;
      }
      if (HWND edit = inputs_.control_for_node(id); edit != nullptr && ::IsWindow(edit)) {
        ::SendMessageW(edit, EM_SETSEL, static_cast<WPARAM>(std::min(a16, f16)),
                       static_cast<LPARAM>(std::max(a16, f16)));
      }
      sync_a11y_now();
      break;
    }
    case NVE_A11Y_WIN_ACTION_SCROLL_INTO_VIEW:
      if (host_->scroll_into_view(id) && alive->load(std::memory_order_acquire)) sync_a11y_now();
      break;
    case NVE_A11Y_WIN_ACTION_SET_SCROLL_OFFSET:
      (void)host_->dispatch_scroll(id, action.x, action.y);
      break;
    case NVE_A11Y_WIN_ACTION_SCROLL_BY:
      (void)host_->dispatch_scroll(id, v->scroll_x + action.x, v->scroll_y + action.y);
      break;
    case NVE_A11Y_WIN_ACTION_INCREMENT: dispatch_target_key("ArrowUp", VK_UP); break;
    case NVE_A11Y_WIN_ACTION_DECREMENT: dispatch_target_key("ArrowDown", VK_DOWN); break;
    case NVE_A11Y_WIN_ACTION_SHOW_CONTEXT_MENU: dispatch_target_key("ContextMenu", VK_APPS); break;
    default: break;
  }
}

void NveWinHostWindow::drain_a11y_actions() {
  const auto alive = alive_;
  std::vector<QueuedA11yAction> batch;
  {
    std::lock_guard<std::mutex> lock(a11y_mu_);
    batch.swap(a11y_actions_);
  }
  for (const QueuedA11yAction& action : batch) {
    if (!alive->load(std::memory_order_acquire) || hwnd_ == nullptr) break;
    execute_a11y_action(action);
  }
}
}  // namespace nve::win
