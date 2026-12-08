// Portable `nv.segmented_control` Windows `WinNativeViewComponent` lifecycle, UIA actions, and introspection.
#include "Internal.hpp"

#include <array>
#include <memory>

namespace nv::segmented_control_windows {

using nv::segmented_control::SegmentedControlResolvedState;
using nv::segmented_control::SegmentNavKey;
using nv::win::NvWinVisualTree;
using nv::win::WinA11yActionKind;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinSegmentedControlComponent::~WinSegmentedControlComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinSegmentedControlComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables&,
                                                 const host::TableReader& table,
                                                 std::span<const uint32_t> dirty_owners,
                                                 std::span<const uint32_t> detached_owners,
                                                 std::span<const uint32_t> resource_dirty_owners,
                                                 host::ResourceBinder& binder, host::ResourceLookup resources,
                                                 bool full) {
  options_cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                               full);
}

void WinSegmentedControlComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&,
                                               const host::SceneTables&,
                                               std::span<host::MountItem<WinNativeViewHandle>> items,
                                               host::ResourceLookup) {
  host_ = ctx.host;
  nv::win_child::mount_entries(entries_, items);
}

void WinSegmentedControlComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                              const host::SceneTables& tables, const host::TableReader& table,
                                              std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                              std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::segmented_control::resolve_segmented_control_state(scene, tables, table, it.index,
                                                                 options_cache_.find(it.id), e.state);
  }
}

void WinSegmentedControlComponent::unmount_batch(WinNativeSyncContext&,
                                                 std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinSegmentedControlComponent::erase_entry(uint32_t id) {
  options_cache_.erase(id);
  nv::win_child::erase_entry(entries_, id, *this);
}

const SegmentedControlResolvedState* WinSegmentedControlComponent::state_for(uint32_t node_id) const noexcept {
  return nv::win_child::state_for_node(entries_, node_id);
}

bool WinSegmentedControlComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                                      const WinNativeA11yAction& action) {
  host_ = ctx.host;
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) return false;
  const auto& st = it->second.state;

  std::optional<size_t> next_idx;
  if (action.kind == WinA11yActionKind::SetValue) {
    if (host_ == nullptr || st.effective_disabled()) return true;
    for (size_t i = 0u; i < st.options.size(); ++i) {
      if (st.options[i].value == action.text || st.options[i].label == action.text) {
        if (!st.options[i].disabled) next_idx = i;
        break;
      }
    }
    if (!next_idx.has_value()) return true;
  } else if (action.kind == WinA11yActionKind::Increment || action.kind == WinA11yActionKind::Decrement) {
    if (host_ == nullptr || st.effective_disabled()) return true;
    const SegmentNavKey key =
        (action.kind == WinA11yActionKind::Increment) ? SegmentNavKey::ArrowRight : SegmentNavKey::ArrowLeft;
    next_idx = nv::segmented_control::resolve_segment_nav(key, st.valid_selected_index(), st.disabled_mask(),
                                                          st.options.size(), st.rtl);
    if (!next_idx.has_value()) return true;
  } else {
    return false;
  }

  if (st.valid_selected_index() == *next_idx) return true;

  const std::array<uint32_t, 6> words{nv::segmented_control::encode_segment_index(*next_idx), 0u, 0u, 0u, 0u, 0u};
  (void)host_->dispatch_table_event(NV_TABLE_SEGMENTED_CONTROL_KEY, node_id, NV_SEGMENTED_CONTROL_EVENT_CHANGE, words);
  return true;
}

#if !defined(_WIN32)
bool WinSegmentedControlComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinSegmentedControlComponent::clear() noexcept {
  options_cache_.clear();
  entries_.clear();
}
void WinSegmentedControlComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) {
  host_ = ctx.host;
}
void WinSegmentedControlComponent::detach_native_children() noexcept {}
bool WinSegmentedControlComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t,
                                                         intptr_t*) {
  return false;
}
#endif

namespace {

const WinSegmentedControlComponent* find_segmented_control_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinSegmentedControlComponent*>(
      tree.components().find_native_by_key(NV_TABLE_SEGMENTED_CONTROL_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_segmented_control_native_component() {
  return std::make_unique<WinSegmentedControlComponent>();
}

size_t segmented_control_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_segmented_control_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const SegmentedControlResolvedState* segmented_control_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_segmented_control_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND segmented_control_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_segmented_control_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::segmented_control_windows
