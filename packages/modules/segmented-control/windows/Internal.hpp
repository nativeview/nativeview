// Internal shared declaration for the `nv.segmented_control` Windows `WinNativeViewComponent` leaf.
#pragma once

#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>
#include <nv/segmented_control/windows/component.hpp>
#include <nv/win_child_hwnd.hpp>
#include <nv/windows/host.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <span>
#include <unordered_map>

namespace nv::segmented_control_windows {

class WinSegmentedControlComponent final : public nv::win::WinNativeViewComponent,
                                           public nv::win::WinNativeChildHook {
 public:
  struct Entry {
    nv::segmented_control::SegmentedControlResolvedState state;
#if defined(_WIN32)
    HWND hwnd = nullptr;
    HFONT font = nullptr;
    nv::win_child::FontKey font_key;
    HBRUSH bg_brush = nullptr;
    uint32_t bg_brush_rgba = 0u;
    bool rtl_sent = false;
    bool enabled_sent = true;
    bool props_synced = false;
    float scale = 1.0f;
    nv::win_child::PlacementState placement;
#endif
  };

  ~WinSegmentedControlComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SEGMENTED_CONTROL_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::segmented_control::measure_segmented_control_leaf(input, options_cache_.find(input.node_id), out_w, out_h);
  }
  [[nodiscard]] bool take_leaf_measure_dirty() noexcept override { return options_cache_.take_layout_dirty(); }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, const nv::win::WinNativeViewHandle& handle) const noexcept override {
    if (handle.hwnd == nullptr) return false;
    const auto it = entries_.find(node_id);
    return it != entries_.end() && !it->second.state.defer_to_children() && !it->second.state.effective_disabled();
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override;

  void mount_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<nv::win::WinNativeViewHandle>> items, host::ResourceLookup) override;

  void sync_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<nv::win::WinNativeViewHandle>> items,
                  std::span<const uint32_t> detached_owners) override;

  void unmount_batch(nv::win::WinNativeSyncContext&,
                     std::span<host::UnmountItem<nv::win::WinNativeViewHandle>> items) override;

  bool focus(nv::win::WinNativeSyncContext&, nv::win::WinNativeViewHandle& handle) override;
  void blur(nv::win::WinNativeSyncContext&, nv::win::WinNativeViewHandle&) override {}
  void clear() noexcept override;

  // --- WinNativeChildHook ----------------------------------------------------------------------
  void sync_native_children(nv::win::WinNativeSyncContext& ctx, nv::win::NvWinVisualTree& tree) override;
  void detach_native_children() noexcept override;
  bool handle_parent_message(nv::win::WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam, intptr_t lparam,
                             intptr_t* out_result) override;
  bool handle_a11y_action(nv::win::WinNativeSyncContext& ctx, uint32_t node_id,
                          const nv::win::WinNativeA11yAction& action) override;

  // --- Introspection ---------------------------------------------------------------------------
  [[nodiscard]] size_t count() const noexcept { return entries_.size(); }
  [[nodiscard]] const nv::segmented_control::SegmentedControlResolvedState* state_for(uint32_t node_id) const noexcept;
#if defined(_WIN32)
  [[nodiscard]] HWND hwnd_for(uint32_t node_id) const noexcept;
  void destroy_hwnd(Entry& e) noexcept;
  void create_hwnd(uint32_t node_id, Entry& e, bool rtl);
  void update_hwnd(Entry& e, const nv::win::WinNodeVisual& v, const nv::win::PaintFrame& frame, float scale);
#endif

 private:
#if defined(_WIN32)
  template <class Handle, class SyncCtx, class Tree, class Owner>
  friend void nv::win_child::sync_rtl_child_controls(SyncCtx&, Tree&, Owner&);
#endif
  void erase_entry(uint32_t id);

#if defined(_WIN32)
  void paint_hwnd(HWND hwnd, uint32_t node_id) noexcept;
  void dispatch_segment_index(uint32_t node_id, size_t idx);
  static LRESULT CALLBACK window_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam);

  HWND parent_ = nullptr;
  void (*on_tab_)(void*, bool) = nullptr;
  void* window_user_ = nullptr;
  uint16_t next_control_id_ = 8000u;
  bool busy_ = false;
  std::unordered_map<HWND, uint32_t> by_hwnd_;
#endif

  nv::win::NvWinHost* host_ = nullptr;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::segmented_control::SegmentedOptionsCache options_cache_;
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::segmented_control_windows
