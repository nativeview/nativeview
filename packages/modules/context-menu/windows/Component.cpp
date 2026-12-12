// Portable `nv.context_menu` Windows `WinNativeViewComponent` lifecycle and event routing.
#include "Internal.hpp"

#include <array>
#include <memory>

namespace nv::context_menu_windows {

WinContextMenuComponent::~WinContextMenuComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinContextMenuComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables&,
                                            const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                            std::span<const uint32_t> detached_owners,
                                            std::span<const uint32_t> resource_dirty_owners,
                                            host::ResourceBinder& binder, host::ResourceLookup resources, bool full) {
  cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources, full);
}

void WinContextMenuComponent::mount_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader&,
                                          const host::SceneTables&,
                                          std::span<host::MountItem<nv::win::WinNativeViewHandle>> items,
                                          host::ResourceLookup) {
  host_ = ctx.host;
  for (auto& it : items) {
    entries_.try_emplace(it.id);
    *it.handle = nv::win::WinNativeViewHandle{nullptr};
  }
}

void WinContextMenuComponent::sync_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                         const host::SceneTables& tables, const host::TableReader& table,
                                         std::span<const host::SyncItem<nv::win::WinNativeViewHandle>> items,
                                         std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) {
    cache_.erase(id);
    entries_.erase(id);
  }
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::context_menu::resolve_state(scene, tables, table, it.index, cache_.find(it.id), e.state);
    if (const NvLayoutRect* rect = scene.rect(it.index)) {
      e.x = rect->x;
      e.y = rect->y;
      e.w = rect->width;
      e.h = rect->height;
    }
  }
}

void WinContextMenuComponent::unmount_batch(nv::win::WinNativeSyncContext&,
                                            std::span<host::UnmountItem<nv::win::WinNativeViewHandle>> items) {
  for (const auto& it : items) {
    cache_.erase(it.id);
    entries_.erase(it.id);
  }
}

void WinContextMenuComponent::clear() noexcept {
  cache_.clear();
  entries_.clear();
}

void WinContextMenuComponent::sync_native_children(nv::win::WinNativeSyncContext& ctx, nv::win::NvWinVisualTree&) {
  host_ = ctx.host;
}

void WinContextMenuComponent::detach_native_children() noexcept {}

void WinContextMenuComponent::dispatch_event(uint32_t node_id, uint32_t event_id, uint32_t w0) {
  if (host_ == nullptr) return;
  const std::array<uint32_t, 6> words{w0, 0u, 0u, 0u, 0u, 0u};
  (void)host_->dispatch_table_event(NV_TABLE_CONTEXT_MENU_KEY, node_id, event_id, words);
}

bool WinContextMenuComponent::handle_a11y_action(nv::win::WinNativeSyncContext& ctx, uint32_t node_id,
                                                 const nv::win::WinNativeA11yAction& action) {
  host_ = ctx.host;
  if (action.kind != nv::win::WinA11yActionKind::ShowContextMenu) return false;
  const auto it = entries_.find(node_id);
  if (it == entries_.end() || it->second.state.effective_disabled()) return false;
  present_popup(ctx, node_id, static_cast<int>(it->second.x), static_cast<int>(it->second.y));
  return true;
}

#if !defined(_WIN32)
bool WinContextMenuComponent::handle_parent_message(nv::win::WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t,
                                                    intptr_t*) {
  return false;
}
void WinContextMenuComponent::present_popup(nv::win::WinNativeSyncContext&, uint32_t, int, int) {}
#endif

std::unique_ptr<nv::win::WinNativeViewComponent> make_context_menu_native_component() {
  return std::make_unique<WinContextMenuComponent>();
}

}  // namespace nv::context_menu_windows
