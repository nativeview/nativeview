// Portable `nv.context_menu` Windows `WinNativeViewComponent` lifecycle and event routing.
#include "Internal.hpp"

#include <algorithm>
#include <array>
#include <memory>

namespace nv::context_menu_windows {

WinContextMenuComponent::~WinContextMenuComponent() {
  alive_->store(false, std::memory_order_release);
  clear_active_scrub_owner();
  remove_parent_subclass();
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
  for (auto& it : items) { entries_.try_emplace(it.id); *it.handle = nv::win::WinNativeViewHandle{nullptr}; }
}

void WinContextMenuComponent::sync_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                         const host::SceneTables& tables, const host::TableReader& table,
                                         std::span<const host::SyncItem<nv::win::WinNativeViewHandle>> items,
                                         std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) {
    if (active_menu_node_id_ == id) dismiss_active_menu();
    cache_.erase(id); entries_.erase(id);
  }
  nv::context_menu::ContextMenuResolvedState next;
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    if (nv::context_menu::resolve_state(scene, tables, table, it.index, cache_.find(it.id), next)) {
      const bool dismiss_bumped = e.synced && e.state.dismiss_revision != next.dismiss_revision;
      e.state = std::move(next); e.synced = true;
      if (active_menu_node_id_ == it.id && (e.state.effective_disabled() || dismiss_bumped)) dismiss_active_menu();
    }
    if (const NvLayoutRect* r = scene.rect(it.index)) { e.x = r->x; e.y = r->y; e.w = r->width; e.h = r->height; }
  }
}

void WinContextMenuComponent::unmount_batch(nv::win::WinNativeSyncContext&,
                                            std::span<host::UnmountItem<nv::win::WinNativeViewHandle>> items) {
  for (const auto& it : items) {
    if (active_menu_node_id_ == it.id) dismiss_active_menu();
    cache_.erase(it.id); entries_.erase(it.id);
  }
}

void WinContextMenuComponent::clear() noexcept {
  dismiss_active_menu(); cache_.clear(); entries_.clear(); paint_order_.clear(); tree_ = nullptr;
}

void WinContextMenuComponent::sync_native_children(nv::win::WinNativeSyncContext& ctx, nv::win::NvWinVisualTree& tree) {
  host_ = ctx.host; tree_ = &tree;
  if (ctx.scale > 0.0f) active_scale_ = ctx.scale;
  install_parent_subclass(ctx.parent_hwnd);
  paint_order_.clear();
  if (entries_.empty()) return;
  paint_order_.reserve(entries_.size());
  struct OrderVisitor {
    std::unordered_map<uint32_t, Entry>& entries;
    std::vector<uint32_t>& order;
    bool enter(const nv::win::WinNodeVisual& node, const nv::win::PaintFrame& f) const {
      if (const auto it = entries.find(node.id); it != entries.end()) {
        it->second.x = f.rect.x; it->second.y = f.rect.y; it->second.w = f.rect.width; it->second.h = f.rect.height;
        order.push_back(node.id);
      }
      return true;
    }
    void leave(const nv::win::WinNodeVisual&, const nv::win::PaintFrame&, bool) const noexcept {}
  };
  tree.walk(OrderVisitor{entries_, paint_order_});
}

void WinContextMenuComponent::detach_native_children() noexcept {
  remove_parent_subclass(); dismiss_active_menu(); paint_order_.clear(); tree_ = nullptr;
}

void WinContextMenuComponent::dispatch_event(uint32_t node_id, uint32_t event_id, uint32_t w0) {
  if (host_ == nullptr || !alive_->load(std::memory_order_acquire)) return;
  const std::array<uint32_t, 6> words{w0, 0u, 0u, 0u, 0u, 0u};
  (void)host_->dispatch_table_event(NV_TABLE_CONTEXT_MENU_KEY, node_id, event_id, words);
}

bool WinContextMenuComponent::handle_a11y_action(nv::win::WinNativeSyncContext& ctx, uint32_t node_id,
                                                 const nv::win::WinNativeA11yAction& action) {
  host_ = ctx.host;
  if (action.kind != nv::win::WinA11yActionKind::ShowContextMenu) return false;
  const auto it = entries_.find(node_id);
  if (it == entries_.end() || it->second.state.effective_disabled()) return false;
  present_popup_logical(ctx, node_id, it->second.x, it->second.y);
  return true;
}

#if !defined(_WIN32)
void WinContextMenuComponent::install_parent_subclass(void*) noexcept {}
void WinContextMenuComponent::remove_parent_subclass() noexcept { subclassed_hwnd_ = nullptr; }
void WinContextMenuComponent::clear_active_scrub_owner() noexcept {}
bool WinContextMenuComponent::handle_parent_message(nv::win::WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) { return false; }
bool WinContextMenuComponent::handle_menu_filter_message(uint32_t, uintptr_t, int, int) { return false; }
uint32_t WinContextMenuComponent::hit_test_menu_target(float, float) const noexcept { return 0u; }
uint32_t WinContextMenuComponent::accessory_node_at_screen(int, int) const noexcept { return 0u; }
uint32_t WinContextMenuComponent::dispatch_scrub(NvInteractionEvent, int, int, uint32_t) { return 0u; }
void WinContextMenuComponent::present_popup(nv::win::WinNativeSyncContext&, uint32_t, int, int, bool) {}
void WinContextMenuComponent::present_popup_logical(nv::win::WinNativeSyncContext&, uint32_t, float, float) {}
void WinContextMenuComponent::present_accessories(nv::win::WinNativeSyncContext&, uint32_t, int, int) {}
void WinContextMenuComponent::dismiss_accessories() noexcept { active_accessories_.clear(); }
void WinContextMenuComponent::dismiss_active_menu() noexcept { dismiss_accessories(); active_menu_node_id_ = 0u; }
#endif

std::unique_ptr<nv::win::WinNativeViewComponent> make_context_menu_native_component() {
  return std::make_unique<WinContextMenuComponent>();
}

}  // namespace nv::context_menu_windows
