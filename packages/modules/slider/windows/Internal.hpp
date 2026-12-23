// Internal shared declaration for the `nv.slider` Windows `WinNativeViewComponent` leaf.
#pragma once

#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>
#include <nv/slider/windows/component.hpp>
#include <nv/win_child_hwnd.hpp>
#include <nv/windows/host.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <span>
#include <unordered_map>

namespace nv::slider_windows {

class WinSliderComponent final : public nv::win::WinNativeViewComponent, public nv::win::WinNativeChildHook {
 public:
  struct Entry {
    nv::slider::SliderResolvedState state;
#if defined(_WIN32)
    HWND hwnd = nullptr;
    HBRUSH bg_brush = nullptr;
    uint32_t bg_brush_rgba = 0u;
    bool vertical_sent = false;
    bool rtl_sent = false;
    bool fluid_sent = false;
    bool enabled_sent = true;
    int pos_sent = -1;
    bool dirty_since_commit = false;
    float last_emitted = 0.0f;
    bool fluid_dragging = false;
    float fluid_active_t = 0.0f;
    float fluid_stretch_px = 0.0f;
    float scale_sent = 1.0f;
    bool props_synced = false;
    nv::win_child::PlacementState placement;
#endif
  };

  ~WinSliderComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SLIDER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::slider::measure_slider_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, const nv::win::WinNativeViewHandle& handle) const noexcept override {
    const auto* s = nv::win_child::pointer_owner_state(entries_, node_id, handle);
    return s != nullptr && !s->has_degenerate_range();
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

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
  bool handle_parent_message(nv::win::WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                             intptr_t lparam, intptr_t* out_result) override;
  bool handle_a11y_action(nv::win::WinNativeSyncContext& ctx, uint32_t node_id,
                          const nv::win::WinNativeA11yAction& action) override;

  // --- Introspection ---------------------------------------------------------------------------
  [[nodiscard]] size_t count() const noexcept { return entries_.size(); }
  [[nodiscard]] const nv::slider::SliderResolvedState* state_for(uint32_t node_id) const noexcept;
#if defined(_WIN32)
  [[nodiscard]] HWND hwnd_for(uint32_t node_id) const noexcept;
  void destroy_hwnd(Entry& e) noexcept;
#endif

 private:
  void erase_entry(uint32_t id);

#if defined(_WIN32)
  void create_hwnd(uint32_t node_id, Entry& e, bool vertical, bool rtl, bool fluid);
  void update_hwnd(Entry& e, const nv::win::PaintFrame& frame, float scale);
  void reconcile_pos(Entry& e, bool force = false) noexcept;
  bool on_scroll(WPARAM wparam, LPARAM lparam);
  void paint_fluid_hwnd(HWND hwnd, const Entry& e) const noexcept;
  void handle_fluid_pointer(HWND hwnd, uint32_t node_id, int px, int py);
  void finish_fluid_drag(HWND hwnd, uint32_t node_id, bool commit);
  bool step_fluid_key(HWND hwnd, uint32_t node_id, WPARAM vk);
  static LRESULT CALLBACK fluid_wnd_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam);
  static LRESULT CALLBACK control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam, UINT_PTR node_id,
                                       DWORD_PTR self_ptr);

  HWND parent_ = nullptr;
  void (*on_tab_)(void*, bool) = nullptr;
  void* window_user_ = nullptr;
  uint16_t next_control_id_ = 6000u;
  bool busy_ = false;
  std::unordered_map<HWND, uint32_t> by_hwnd_;
#endif

  nv::win::NvWinHost* host_ = nullptr;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::slider_windows
