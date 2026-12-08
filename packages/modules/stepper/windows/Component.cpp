// Portable `nv.stepper` Windows `WinNativeViewComponent` lifecycle, UIA actions, and introspection.
#include "Internal.hpp"

#include <array>
#include <cmath>
#include <cstdlib>
#include <memory>
#include <string>

namespace nv::stepper_windows {

using nv::stepper::StepperResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinA11yActionKind;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinStepperComponent::~WinStepperComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinStepperComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                                      std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  nv::win_child::mount_entries(entries_, items);
}

void WinStepperComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                     const host::SceneTables& tables, const host::TableReader& table,
                                     std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                     std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::stepper::resolve_stepper_state(scene, tables, table, it.index, e.state);
  }
}

void WinStepperComponent::unmount_batch(WinNativeSyncContext&,
                                        std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinStepperComponent::erase_entry(uint32_t id) { nv::win_child::erase_entry(entries_, id, *this); }

const StepperResolvedState* WinStepperComponent::state_for(uint32_t node_id) const noexcept {
  return nv::win_child::state_for_node(entries_, node_id);
}

void WinStepperComponent::dispatch_stepper_value(uint32_t node_id, float next_val) {
  if (host_ == nullptr) return;
  const auto comp_alive = alive_;
  const auto host_alive = host_->alive_token();
  nv::win::NvWinHost* const host = host_;
  const std::array<uint32_t, 6> words{nv::stepper::encode_stepper_value(next_val), 0u, 0u, 0u, 0u, 0u};
  (void)host->dispatch_table_event(NV_TABLE_STEPPER_KEY, node_id, NV_STEPPER_EVENT_CHANGE, words);
  if (comp_alive->load(std::memory_order_acquire) && host_alive->load(std::memory_order_acquire) &&
      host_ != nullptr && entries_.find(node_id) != entries_.end()) {
    (void)host_->dispatch_table_event(NV_TABLE_STEPPER_KEY, node_id, NV_STEPPER_EVENT_COMMIT, words);
  }
}

bool WinStepperComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                             const WinNativeA11yAction& action) {
  host_ = ctx.host;
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) return false;
  const auto& st = it->second.state;

  std::optional<float> next_val;
  if (action.kind == WinA11yActionKind::Increment || action.kind == WinA11yActionKind::Decrement) {
    if (host_ == nullptr || st.effective_disabled() || st.has_degenerate_range()) return true;
    next_val = st.step_by(action.kind == WinA11yActionKind::Increment ? 1 : -1);
  } else if (action.kind == WinA11yActionKind::SetNumericValue) {
    if (host_ == nullptr || st.effective_disabled() || st.has_degenerate_range() ||
        !std::isfinite(action.numeric_value)) {
      return true;
    }
    const float clamped = nv::stepper::clamp_stepper_value(static_cast<float>(action.numeric_value), st.min, st.max);
    if (clamped != st.clamped_value()) next_val = clamped;
  } else if (action.kind == WinA11yActionKind::SetValue) {
    if (host_ == nullptr || st.effective_disabled() || st.has_degenerate_range()) return true;
    std::string_view sv = action.text;
    while (!sv.empty() && (sv.front() == ' ' || sv.front() == '\t' || sv.front() == '\r' || sv.front() == '\n')) {
      sv.remove_prefix(1u);
    }
    while (!sv.empty() && (sv.back() == ' ' || sv.back() == '\t' || sv.back() == '\r' || sv.back() == '\n')) {
      sv.remove_suffix(1u);
    }
    if (sv.empty()) return true;
    const std::string buf(sv);
    char* end = nullptr;
    const double parsed = std::strtod(buf.c_str(), &end);
    if (end != buf.c_str() + buf.size() || !std::isfinite(parsed)) return true;
    const float clamped = nv::stepper::clamp_stepper_value(static_cast<float>(parsed), st.min, st.max);
    if (clamped != st.clamped_value()) next_val = clamped;
  } else {
    return false;
  }

  if (next_val.has_value()) {
    dispatch_stepper_value(node_id, *next_val);
  }
  return true;
}

#if !defined(_WIN32)
bool WinStepperComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinStepperComponent::clear() noexcept { entries_.clear(); }
void WinStepperComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinStepperComponent::detach_native_children() noexcept {}
bool WinStepperComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
#endif

namespace {

const WinStepperComponent* find_stepper_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinStepperComponent*>(tree.components().find_native_by_key(NV_TABLE_STEPPER_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_stepper_native_component() {
  return std::make_unique<WinStepperComponent>();
}

size_t stepper_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_stepper_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const StepperResolvedState* stepper_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_stepper_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND stepper_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_stepper_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::stepper_windows
