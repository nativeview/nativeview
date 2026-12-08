// Portable `nv.time_picker` Windows `WinNativeViewComponent` lifecycle and introspection.
#include "Internal.hpp"

#include <array>
#include <memory>

namespace nv::time_picker_windows {

using nv::time_picker::TimePickerResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinA11yActionKind;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinTimePickerComponent::~WinTimePickerComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinTimePickerComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&,
                                         const host::SceneTables&,
                                         std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  nv::win_child::mount_entries(entries_, items);
}

void WinTimePickerComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                        const host::SceneTables& tables, const host::TableReader& table,
                                        std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                        std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::time_picker::resolve_time_picker_state(scene, tables, table, it.index, e.state);
  }
}

void WinTimePickerComponent::unmount_batch(WinNativeSyncContext&,
                                           std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinTimePickerComponent::erase_entry(uint32_t id) { nv::win_child::erase_entry(entries_, id, *this); }

const TimePickerResolvedState* WinTimePickerComponent::state_for(uint32_t node_id) const noexcept {
  return nv::win_child::state_for_node(entries_, node_id);
}

bool WinTimePickerComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                                const WinNativeA11yAction& action) {
  host_ = ctx.host;
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) return false;
  const auto& st = it->second.state;

  int32_t next_secs = nv::time_picker::kTimeNone;
  if (action.kind == WinA11yActionKind::SetValue) {
    if (host_ == nullptr || st.effective_disabled()) return true;
    if (!action.text.empty()) {
      const auto parsed = nv::time_picker::parse_time_input(action.text);
      if (!parsed) return true;
      const auto [lo, hi] = st.normalized_bounds();
      next_secs = nv::time_picker::clamp_time(*parsed, lo, hi);
    }
  } else if (action.kind == WinA11yActionKind::Increment || action.kind == WinA11yActionKind::Decrement) {
    if (host_ == nullptr || st.effective_disabled()) return true;
    const int32_t delta = (action.kind == WinA11yActionKind::Increment) ? 1 : -1;
    const auto stepped = nv::time_picker::step_time_seconds(st.clamped_value(), st.min, st.max,
                                                            st.normalized_step_seconds(), delta);
    if (!stepped.has_value()) return true;
    next_secs = *stepped;
  } else {
    return false;
  }

  const auto comp_alive = alive_;
  const std::array<uint32_t, 6> words{nv::time_picker::encode_time_payload(next_secs), 0u, 0u, 0u, 0u, 0u};
  nv::win::NvWinHost* const host = host_;
  (void)host->dispatch_table_event(NV_TABLE_TIME_PICKER_KEY, node_id, NV_TIME_PICKER_EVENT_CHANGE, words);
#if defined(_WIN32)
  if (comp_alive->load(std::memory_order_acquire)) {
    if (const auto cur = entries_.find(node_id); cur != entries_.end()) reconcile_time(cur->second, true);
  }
#endif
  return true;
}

#if !defined(_WIN32)
bool WinTimePickerComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinTimePickerComponent::clear() noexcept { entries_.clear(); }
void WinTimePickerComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinTimePickerComponent::detach_native_children() noexcept {}
bool WinTimePickerComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
#endif

namespace {

const WinTimePickerComponent* find_time_picker_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinTimePickerComponent*>(tree.components().find_native_by_key(NV_TABLE_TIME_PICKER_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_time_picker_native_component() {
  return std::make_unique<WinTimePickerComponent>();
}

size_t time_picker_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_time_picker_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const TimePickerResolvedState* time_picker_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_time_picker_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND time_picker_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_time_picker_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::time_picker_windows
