// Portable `nv.slider` Windows `WinNativeViewComponent` lifecycle and introspection.
#include "Internal.hpp"

#include <memory>

namespace nv::slider_windows {

using nv::slider::SliderResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinSliderComponent::~WinSliderComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinSliderComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                                     std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  nv::win_child::mount_entries(entries_, items);
}

void WinSliderComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                    const host::SceneTables& tables, const host::TableReader& table,
                                    std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                    std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::slider::resolve_slider_state(scene, tables, table, it.index, e.state);
  }
}

void WinSliderComponent::unmount_batch(WinNativeSyncContext&,
                                       std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinSliderComponent::erase_entry(uint32_t id) { nv::win_child::erase_entry(entries_, id, *this); }

const SliderResolvedState* WinSliderComponent::state_for(uint32_t node_id) const noexcept {
  return nv::win_child::state_for_node(entries_, node_id);
}

#if !defined(_WIN32)
bool WinSliderComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinSliderComponent::clear() noexcept { entries_.clear(); }
void WinSliderComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinSliderComponent::detach_native_children() noexcept {}
bool WinSliderComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
#endif

namespace {

const WinSliderComponent* find_slider_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinSliderComponent*>(tree.components().find_native_by_key(NV_TABLE_SLIDER_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_slider_native_component() {
  return std::make_unique<WinSliderComponent>();
}

size_t slider_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_slider_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const SliderResolvedState* slider_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_slider_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND slider_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_slider_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::slider_windows
