// Portable `nve.text_input` Windows `WinNativeViewComponent` lifecycle & introspection.
#include "NveWinTextInputInternal.hpp"

#include <nve/text_input/text_input_hints.hpp>

#include <memory>
#include <utility>

namespace nve::text_input_windows {

using nve::text_input::TextInputSnapshot;
using nve::win::NveWinVisualTree;
using nve::win::WinNativeA11yAction;
using nve::win::WinNativeSyncContext;
using nve::win::WinNativeViewComponent;
using nve::win::WinNativeViewHandle;

WinTextInputComponent::~WinTextInputComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

uint16_t WinTextInputComponent::subtag(const host::SceneReader& scene, const host::SceneTables&,
                                       uint32_t index) const noexcept {
  return nve::text_input::text_input_subtag(scene, index, true);
}

void WinTextInputComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                                        std::span<host::MountItem<WinNativeViewHandle>> items) {
  host_ = ctx.host;
  for (auto& it : items) {
    fields_[it.id];
    *it.handle = WinNativeViewHandle{nullptr};
  }
}

void WinTextInputComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                       const host::SceneTables&, const host::TableReader& table,
                                       std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                       std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_field(id);
  for (const auto& it : items) {
    Field& f = fields_[it.id];
    (void)nve::text_input::read_text_input_snapshot(scene, table, it.index, f.snap);
  }
}

void WinTextInputComponent::unmount_batch(WinNativeSyncContext&,
                                          std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_field(it.id);
}

void WinTextInputComponent::erase_field(uint32_t id) {
  const auto it = fields_.find(id);
  if (it == fields_.end()) return;
#if defined(_WIN32)
  destroy_hwnd(it->second);
#endif
  fields_.erase(it);
}

const TextInputSnapshot* WinTextInputComponent::snapshot_for(uint32_t node_id) const noexcept {
  const auto it = fields_.find(node_id);
  return it != fields_.end() ? &it->second.snap : nullptr;
}

#if !defined(_WIN32)
bool WinTextInputComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
bool WinTextInputComponent::is_composing(const WinNativeViewHandle&) const noexcept { return false; }
void WinTextInputComponent::clear() noexcept { fields_.clear(); }
void WinTextInputComponent::sync_native_children(WinNativeSyncContext& ctx, const NveWinVisualTree&) {
  host_ = ctx.host;
}
void WinTextInputComponent::detach_native_children() noexcept {}
bool WinTextInputComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
bool WinTextInputComponent::handle_a11y_action(WinNativeSyncContext&, uint32_t, const WinNativeA11yAction&) {
  return false;
}
#endif

namespace {

const WinTextInputComponent* find_component(const NveWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinTextInputComponent*>(tree.components().find_native_by_key(NVE_TABLE_TEXT_INPUT_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_text_input_component() {
  return std::make_unique<WinTextInputComponent>();
}

size_t text_input_count(const NveWinVisualTree& tree) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const TextInputSnapshot* text_input_snapshot(const NveWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->snapshot_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND control_for_node(const NveWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}

std::string control_text(HWND control) { return read_control_text_win32(control); }
#endif

}  // namespace nve::text_input_windows
