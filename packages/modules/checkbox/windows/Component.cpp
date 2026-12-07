// Portable `nv.checkbox` Windows `WinNativeViewComponent` lifecycle and introspection.
#include "Internal.hpp"

#include <memory>

namespace nv::checkbox_windows {

using nv::checkbox::CheckboxResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinCheckboxComponent::~WinCheckboxComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinCheckboxComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                                       std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  nv::win_child::mount_entries(entries_, items);
}

void WinCheckboxComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                      const host::SceneTables& tables, const host::TableReader& table,
                                      std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                      std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::checkbox::resolve_checkbox_state(scene, tables, table, it.index, e.state);
  }
}

void WinCheckboxComponent::unmount_batch(WinNativeSyncContext&,
                                         std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinCheckboxComponent::erase_entry(uint32_t id) { nv::win_child::erase_entry(entries_, id, *this); }

const CheckboxResolvedState* WinCheckboxComponent::state_for(uint32_t node_id) const noexcept {
  return nv::win_child::state_for_node(entries_, node_id);
}

#if !defined(_WIN32)
bool WinCheckboxComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinCheckboxComponent::clear() noexcept { entries_.clear(); }
void WinCheckboxComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinCheckboxComponent::detach_native_children() noexcept {}
bool WinCheckboxComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
bool WinCheckboxComponent::handle_a11y_action(WinNativeSyncContext&, uint32_t, const WinNativeA11yAction&) {
  return false;
}
#endif

namespace {

const WinCheckboxComponent* find_checkbox_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinCheckboxComponent*>(tree.components().find_native_by_key(NV_TABLE_CHECKBOX_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_checkbox_native_component() {
  return std::make_unique<WinCheckboxComponent>();
}

size_t checkbox_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_checkbox_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const CheckboxResolvedState* checkbox_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_checkbox_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND checkbox_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_checkbox_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::checkbox_windows
