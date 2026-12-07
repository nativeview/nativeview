// Portable `nv.slider` Windows `WinNativeViewComponent` lifecycle and introspection.
#include "Internal.hpp"

#include <array>
#include <cmath>
#include <memory>

namespace nv::slider_windows {

using nv::slider::SliderResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinA11yActionKind;
using nv::win::WinNativeA11yAction;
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

bool WinSliderComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                            const WinNativeA11yAction& action) {
  host_ = ctx.host;
  if (action.kind != WinA11yActionKind::SetNumericValue) return false;
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) return false;
  if (host_ == nullptr || it->second.state.effective_disabled() || it->second.state.has_degenerate_range() ||
      !std::isfinite(action.numeric_value)) {
    return true;
  }
  const auto comp_alive = alive_;
  const auto [lo, hi] = it->second.state.normalized_bounds();
  const float qv = nv::slider::quantize_slider_value(static_cast<float>(action.numeric_value), lo, hi,
                                                     it->second.state.step);
  const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
  nv::win::NvWinHost* const host = host_;
  (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, node_id, NV_SLIDER_EVENT_CHANGE, words);
  if (!comp_alive->load(std::memory_order_acquire) || host_ == nullptr) return true;
  (void)host_->dispatch_table_event(NV_TABLE_SLIDER_KEY, node_id, NV_SLIDER_EVENT_COMMIT, words);
#if defined(_WIN32)
  if (comp_alive->load(std::memory_order_acquire)) {
    if (const auto cur = entries_.find(node_id); cur != entries_.end()) reconcile_pos(cur->second, true);
  }
#endif
  return true;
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
