// Portable `nv.select` Windows `WinNativeViewComponent` lifecycle and introspection.
#include "Internal.hpp"

#include <array>
#include <memory>

namespace nv::select_windows {

using nv::select::SelectResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinA11yActionKind;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinSelectComponent::~WinSelectComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinSelectComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables&,
                                       const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                       std::span<const uint32_t> detached_owners,
                                       std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                                       host::ResourceLookup resources, bool full) {
  options_cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                               full);
}

void WinSelectComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                                     std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  nv::win_child::mount_entries(entries_, items);
}

void WinSelectComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                    const host::SceneTables& tables, const host::TableReader& table,
                                    std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                    std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::select::resolve_select_state(scene, tables, table, it.index, options_cache_.find(it.id), e.state);
  }
}

void WinSelectComponent::unmount_batch(WinNativeSyncContext&,
                                       std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinSelectComponent::erase_entry(uint32_t id) {
  options_cache_.erase(id);
  nv::win_child::erase_entry(entries_, id, *this);
}

const SelectResolvedState* WinSelectComponent::state_for(uint32_t node_id) const noexcept {
  return nv::win_child::state_for_node(entries_, node_id);
}

bool WinSelectComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                            const WinNativeA11yAction& action) {
  host_ = ctx.host;
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) return false;
  if (action.kind == WinA11yActionKind::Expand || action.kind == WinA11yActionKind::Collapse) {
#if defined(_WIN32)
    if (it->second.hwnd != nullptr && ::IsWindow(it->second.hwnd) && !it->second.state.effective_disabled()) {
      ::SendMessageW(it->second.hwnd, CB_SHOWDROPDOWN, action.kind == WinA11yActionKind::Expand ? TRUE : FALSE, 0);
    }
#endif
    return true;
  }
  if (action.kind != WinA11yActionKind::SetValue) return false;
  if (host_ == nullptr || it->second.state.effective_disabled()) return true;

  std::optional<size_t> matched;
  const auto& opts = it->second.state.options;
  for (size_t i = 0u; i < opts.size(); ++i) {
    if (opts[i].value == action.text || opts[i].label == action.text) {
      if (!opts[i].disabled) matched = i;
      break;
    }
  }
  if (!matched.has_value()) return true;

  const auto comp_alive = alive_;
  const std::array<uint32_t, 6> words{nv::select::encode_select_index(*matched), 0u, 0u, 0u, 0u, 0u};
  nv::win::NvWinHost* const host = host_;
  (void)host->dispatch_table_event(NV_TABLE_SELECT_KEY, node_id, NV_SELECT_EVENT_CHANGE, words);
#if defined(_WIN32)
  if (comp_alive->load(std::memory_order_acquire)) {
    if (const auto cur = entries_.find(node_id); cur != entries_.end()) reconcile_selection(cur->second, true);
  }
#endif
  return true;
}

#if !defined(_WIN32)
bool WinSelectComponent::probe_native_trigger(const NvLeafMeasureInput&, float&, float&) const { return false; }
bool WinSelectComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinSelectComponent::clear() noexcept {
  options_cache_.clear();
  entries_.clear();
}
void WinSelectComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinSelectComponent::detach_native_children() noexcept {}
bool WinSelectComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
#endif

namespace {

const WinSelectComponent* find_select_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinSelectComponent*>(tree.components().find_native_by_key(NV_TABLE_SELECT_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_select_native_component() {
  return std::make_unique<WinSelectComponent>();
}

size_t select_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_select_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const SelectResolvedState* select_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_select_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND select_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_select_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::select_windows
