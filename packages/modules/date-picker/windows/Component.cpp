// Portable `nv.date_picker` Windows `WinNativeViewComponent` lifecycle and introspection.
#include "Internal.hpp"

#include <array>
#include <memory>

namespace nv::date_picker_windows {

using nv::date_picker::DatePickerResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinA11yActionKind;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinDatePickerComponent::~WinDatePickerComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinDatePickerComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&,
                                         const host::SceneTables&,
                                         std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  nv::win_child::mount_entries(entries_, items);
}

void WinDatePickerComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                        const host::SceneTables& tables, const host::TableReader& table,
                                        std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                        std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::date_picker::resolve_date_picker_state(scene, tables, table, it.index, e.state);
  }
}

void WinDatePickerComponent::unmount_batch(WinNativeSyncContext&,
                                           std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinDatePickerComponent::erase_entry(uint32_t id) { nv::win_child::erase_entry(entries_, id, *this); }

const DatePickerResolvedState* WinDatePickerComponent::state_for(uint32_t node_id) const noexcept {
  return nv::win_child::state_for_node(entries_, node_id);
}

bool WinDatePickerComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                                const WinNativeA11yAction& action) {
  host_ = ctx.host;
  if (action.kind != WinA11yActionKind::SetValue) return false;
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) return false;
  if (host_ == nullptr || it->second.state.effective_disabled()) return true;

  int32_t next_packed = nv::date_picker::kDateNone;
  if (!action.text.empty()) {
    const auto parsed = nv::date_picker::parse_iso_date(action.text);
    if (!parsed) return true;
    const auto [lo, hi] = it->second.state.normalized_bounds();
    next_packed = nv::date_picker::clamp_date(*parsed, lo, hi);
  }

  const auto comp_alive = alive_;
  const std::array<uint32_t, 6> words{nv::date_picker::encode_date_payload(next_packed), 0u, 0u, 0u, 0u, 0u};
  nv::win::NvWinHost* const host = host_;
  (void)host->dispatch_table_event(NV_TABLE_DATE_PICKER_KEY, node_id, NV_DATE_PICKER_EVENT_CHANGE, words);
#if defined(_WIN32)
  if (comp_alive->load(std::memory_order_acquire)) {
    if (const auto cur = entries_.find(node_id); cur != entries_.end()) reconcile_date(cur->second, true);
  }
#endif
  return true;
}

#if !defined(_WIN32)
bool WinDatePickerComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinDatePickerComponent::clear() noexcept { entries_.clear(); }
void WinDatePickerComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinDatePickerComponent::detach_native_children() noexcept {}
bool WinDatePickerComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
#endif

namespace {

const WinDatePickerComponent* find_date_picker_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinDatePickerComponent*>(tree.components().find_native_by_key(NV_TABLE_DATE_PICKER_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_date_picker_native_component() {
  return std::make_unique<WinDatePickerComponent>();
}

size_t date_picker_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_date_picker_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const DatePickerResolvedState* date_picker_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_date_picker_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND date_picker_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_date_picker_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::date_picker_windows
