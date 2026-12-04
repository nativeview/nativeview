// `NveWinHostWindow` UI Automation bridge: scene sync and queued UIA action execution.
#include "NveWinHostWindow.hpp"

#include <nve/host/urls.hpp>

#include <utility>

namespace nve::win {

void NveWinHostWindow::sync_a11y_with_guard(const host::RuntimeSceneGuard& guard) {
  if (a11y_ == nullptr || !a11y_->is_active()) return;
  a11y_->sync_scene(guard, host_->focused_node(), effective_dpi_scale(), options_.title.c_str());
}

void NveWinHostWindow::sync_a11y_now() {
  if (a11y_ == nullptr || host_ == nullptr || !a11y_->is_active()) return;
  auto guard = host_->session().runtime().acquire_scene();
  if (guard) sync_a11y_with_guard(*guard);
}

void NveWinHostWindow::destroy_a11y() noexcept {
  a11y_.reset();
  std::lock_guard<std::mutex> lock(a11y_mu_);
  a11y_actions_.clear();
}

void NveWinHostWindow::enqueue_a11y_action(WinA11yAction action) {
  // Always enqueue + post to the UI thread: `ActionBridge::dispatch` holds its callback-teardown
  // lock, so executing synchronously here could self-deadlock on window destruction or re-enter UIA.
  {
    std::lock_guard<std::mutex> lock(a11y_mu_);
    a11y_actions_.push_back(std::move(action));
  }
  if (HWND target = wake_hwnd_.load(std::memory_order_acquire); target != nullptr) {
    (void)::PostMessageW(target, WM_APP_A11Y_ACTION, 0, 0);
  }
}

void NveWinHostWindow::execute_a11y_action(const WinA11yAction& action) {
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
    case WinA11yActionKind::Click:
    case WinA11yActionKind::Expand:
    case WinA11yActionKind::Collapse:
      if (disabled) break;
      if (action.kind == WinA11yActionKind::Click && !v->wants(NVE_INTERACTION_EVENT_PRESS) &&
          host::openable_link(v->href)) {
        open_link(v->href);
      } else {
        (void)host_->simulate_press(id, v->local.width * 0.5f, v->local.height * 0.5f);
      }
      break;
    case WinA11yActionKind::Focus:
      if (disabled) break;
      (void)host_->set_focused_node(id);
      if (!alive->load(std::memory_order_acquire)) return;
      sync_native_focus(host_->focused_node());
      if (!alive->load(std::memory_order_acquire)) return;
      sync_a11y_now();
      break;
    case WinA11yActionKind::Blur:
      if (host_->focused_node() == id) {
        (void)host_->set_focused_node(0u);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_native_focus(0u);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_a11y_now();
      }
      break;
    case WinA11yActionKind::SetValue:
    case WinA11yActionKind::SetNumericValue:
    case WinA11yActionKind::ReplaceSelectedText:
    case WinA11yActionKind::SetTextSelection: {
      if (disabled) break;
      const WinNativeA11yAction native_act{static_cast<uint32_t>(action.kind), action.numeric_value,
                                           action.anchor_char, action.focus_char, action.text};
      if ((action.kind == WinA11yActionKind::ReplaceSelectedText ||
           action.kind == WinA11yActionKind::SetTextSelection) &&
          host_->focused_node() != id) {
        (void)host_->set_focused_node(id);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_native_focus(host_->focused_node());
        if (!alive->load(std::memory_order_acquire)) return;
      }
      (void)host_->visual_tree().handle_native_a11y_action(id, native_act);
      if (action.kind == WinA11yActionKind::SetTextSelection && alive->load(std::memory_order_acquire)) {
        sync_a11y_now();
      }
      break;
    }
    case WinA11yActionKind::ScrollIntoView:
      if (host_->scroll_into_view(id) && alive->load(std::memory_order_acquire)) sync_a11y_now();
      break;
    case WinA11yActionKind::SetScrollOffset:
      (void)host_->dispatch_scroll(id, action.x, action.y);
      break;
    case WinA11yActionKind::ScrollBy:
      (void)host_->dispatch_scroll(id, v->scroll_x + action.x, v->scroll_y + action.y);
      break;
    case WinA11yActionKind::Increment: dispatch_target_key("ArrowUp", VK_UP); break;
    case WinA11yActionKind::Decrement: dispatch_target_key("ArrowDown", VK_DOWN); break;
    case WinA11yActionKind::ShowContextMenu: dispatch_target_key("ContextMenu", VK_APPS); break;
    default: break;
  }
}

void NveWinHostWindow::drain_a11y_actions() {
  const auto alive = alive_;
  std::vector<WinA11yAction> batch;
  {
    std::lock_guard<std::mutex> lock(a11y_mu_);
    batch.swap(a11y_actions_);
  }
  for (const WinA11yAction& action : batch) {
    if (!alive->load(std::memory_order_acquire) || hwnd_ == nullptr) break;
    execute_a11y_action(action);
  }
}
}  // namespace nve::win
