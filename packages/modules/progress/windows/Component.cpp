// Portable `nv.progress` Windows `WinNativeViewComponent` lifecycle and introspection.
#include "Internal.hpp"

#include <memory>

namespace nv::progress_windows {

using nv::progress::ProgressResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinProgressComponent::~WinProgressComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinProgressComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                                       std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  for (auto& it : items) {
    entries_[it.id];
    *it.handle = WinNativeViewHandle{nullptr};
  }
}

void WinProgressComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                      const host::SceneTables& tables, const host::TableReader& table,
                                      std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                      std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::progress::resolve_progress_state(scene, tables, table, it.index, e.state);
  }
}

void WinProgressComponent::unmount_batch(WinNativeSyncContext&,
                                         std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinProgressComponent::erase_entry(uint32_t id) {
  const auto it = entries_.find(id);
  if (it == entries_.end()) return;
#if defined(_WIN32)
  destroy_hwnd(it->second);
#endif
  entries_.erase(it);
}

const ProgressResolvedState* WinProgressComponent::state_for(uint32_t node_id) const noexcept {
  const auto it = entries_.find(node_id);
  return it != entries_.end() ? &it->second.state : nullptr;
}

#if !defined(_WIN32)
void WinProgressComponent::clear() noexcept { entries_.clear(); }
void WinProgressComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinProgressComponent::detach_native_children() noexcept {}
#endif

namespace {

const WinProgressComponent* find_progress_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinProgressComponent*>(tree.components().find_native_by_key(NV_TABLE_PROGRESS_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_progress_native_component() {
  return std::make_unique<WinProgressComponent>();
}

size_t progress_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_progress_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const ProgressResolvedState* progress_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_progress_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND progress_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_progress_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::progress_windows
