// Portable `nv.toggle` Windows `WinNativeViewComponent` lifecycle and introspection.
#include "Internal.hpp"

#include <memory>

namespace nv::toggle_windows {

using nv::toggle::ToggleResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinToggleComponent::~WinToggleComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinToggleComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                                     std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  for (auto& it : items) {
    entries_[it.id];
    *it.handle = WinNativeViewHandle{nullptr};
  }
}

void WinToggleComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                    const host::SceneTables& tables, const host::TableReader& table,
                                    std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                    std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::toggle::resolve_toggle_state(scene, tables, table, it.index, e.state);
  }
}

void WinToggleComponent::unmount_batch(WinNativeSyncContext&,
                                       std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinToggleComponent::erase_entry(uint32_t id) {
  const auto it = entries_.find(id);
  if (it == entries_.end()) return;
#if defined(_WIN32)
  destroy_hwnd(it->second);
#endif
  entries_.erase(it);
}

const ToggleResolvedState* WinToggleComponent::state_for(uint32_t node_id) const noexcept {
  const auto it = entries_.find(node_id);
  return it != entries_.end() ? &it->second.state : nullptr;
}

#if !defined(_WIN32)
bool WinToggleComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinToggleComponent::clear() noexcept { entries_.clear(); }
void WinToggleComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinToggleComponent::detach_native_children() noexcept {}
bool WinToggleComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
bool WinToggleComponent::handle_a11y_action(WinNativeSyncContext&, uint32_t, const WinNativeA11yAction&) {
  return false;
}
#endif

namespace {

const WinToggleComponent* find_toggle_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinToggleComponent*>(tree.components().find_native_by_key(NV_TABLE_TOGGLE_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_toggle_native_component() {
  return std::make_unique<WinToggleComponent>();
}

size_t toggle_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_toggle_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const ToggleResolvedState* toggle_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_toggle_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND toggle_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_toggle_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::toggle_windows
