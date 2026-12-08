// Portable `nv.color_picker` Windows `WinNativeViewComponent` lifecycle, UIA actions, and introspection.
#include "Internal.hpp"

#include <array>
#include <memory>

namespace nv::color_picker_windows {

using nv::color_picker::ColorPickerResolvedState;
using nv::win::NvWinVisualTree;
using nv::win::WinA11yActionKind;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

WinColorPickerComponent::~WinColorPickerComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

void WinColorPickerComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&,
                                          const host::SceneTables&,
                                          std::span<host::MountItem<WinNativeViewHandle>> items,
                                          host::ResourceLookup) {
  host_ = ctx.host;
  nv::win_child::mount_entries(entries_, items);
}

void WinColorPickerComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                         const host::SceneTables& tables, const host::TableReader& table,
                                         std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                         std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::color_picker::resolve_color_picker_state(scene, tables, table, it.index, e.state);
  }
}

void WinColorPickerComponent::unmount_batch(WinNativeSyncContext&,
                                            std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinColorPickerComponent::erase_entry(uint32_t id) { nv::win_child::erase_entry(entries_, id, *this); }

const ColorPickerResolvedState* WinColorPickerComponent::state_for(uint32_t node_id) const noexcept {
  return nv::win_child::state_for_node(entries_, node_id);
}

bool WinColorPickerComponent::handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id,
                                                 const WinNativeA11yAction& action) {
  host_ = ctx.host;
  const auto it = entries_.find(node_id);
  if (it == entries_.end()) return false;
  const auto& st = it->second.state;

  std::optional<host::Rgba> next_color;
  if (action.kind == WinA11yActionKind::SetValue) {
    if (host_ == nullptr || st.effective_disabled()) return true;
    const auto parsed = nv::color_picker::parse_hex_color(action.text);
    if (!parsed.has_value()) return true;
    next_color = nv::color_picker::normalize_color_alpha(*parsed, st.supports_alpha);
  } else if (action.kind == WinA11yActionKind::Increment || action.kind == WinA11yActionKind::Decrement) {
    if (host_ == nullptr || st.effective_disabled()) return true;
    const float delta = (action.kind == WinA11yActionKind::Increment) ? 15.0f : -15.0f;
    next_color = nv::color_picker::nudge_color_hue(st.normalized_value(), delta, st.supports_alpha);
  } else {
    return false;
  }

  const auto comp_alive = alive_;
  const auto host_alive = host_->alive_token();
  const uint32_t word = nv::color_picker::encode_color_payload(*next_color, st.supports_alpha);
  const std::array<uint32_t, 6> words{word, 0u, 0u, 0u, 0u, 0u};
  nv::win::NvWinHost* const host = host_;
  (void)host->dispatch_table_event(NV_TABLE_COLOR_PICKER_KEY, node_id, NV_COLOR_PICKER_EVENT_CHANGE, words);
  if (comp_alive->load(std::memory_order_acquire) && host_alive->load(std::memory_order_acquire) && host_ != nullptr &&
      entries_.find(node_id) != entries_.end()) {
    (void)host->dispatch_table_event(NV_TABLE_COLOR_PICKER_KEY, node_id, NV_COLOR_PICKER_EVENT_COMMIT, words);
  }
  return true;
}

#if !defined(_WIN32)
bool WinColorPickerComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinColorPickerComponent::clear() noexcept { entries_.clear(); }
void WinColorPickerComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinColorPickerComponent::detach_native_children() noexcept {}
bool WinColorPickerComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
#endif

namespace {

const WinColorPickerComponent* find_color_picker_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinColorPickerComponent*>(
      tree.components().find_native_by_key(NV_TABLE_COLOR_PICKER_KEY));
}

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_color_picker_native_component() {
  return std::make_unique<WinColorPickerComponent>();
}

size_t color_picker_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_color_picker_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const ColorPickerResolvedState* color_picker_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_color_picker_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND color_picker_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_color_picker_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::color_picker_windows
