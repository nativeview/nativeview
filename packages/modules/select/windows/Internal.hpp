// Internal shared declaration for the `nv.select` Windows `WinNativeViewComponent` leaf.
#pragma once

#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>
#include <nv/select/windows/component.hpp>
#include <nv/win_child_hwnd.hpp>
#include <nv/windows/host.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <span>
#include <string>
#include <unordered_map>
#include <vector>

namespace nv::select_windows {

class WinSelectComponent final : public nv::win::WinNativeViewComponent, public nv::win::WinNativeChildHook {
 public:
  struct Entry {
    nv::select::SelectResolvedState state;
#if defined(_WIN32)
    HWND hwnd = nullptr;
    HFONT font = nullptr;
    nv::win_child::FontKey font_key;
    HBRUSH bg_brush = nullptr;
    uint32_t bg_brush_rgba = 0u;
    bool rtl_sent = false;
    bool enabled_sent = true;
    int sel_sent = -2;
    std::string placeholder_sent;
    std::vector<nv::select::SelectOption> options_sent;
    bool props_synced = false;
    nv::win_child::PlacementState placement;
#endif
  };

  ~WinSelectComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SELECT_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  /// Sizes the trigger to a real `WC_COMBOBOXW` fitting its placeholder and longest option label, so
  /// the frame matches the selection field Windows sizes from the font. Off the window's UI thread
  /// it falls back to the shared content measure at the last native height.
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::select::measure_native_select_leaf(
        input, native_h_, [&](float& w, float& h) { return probe_native_trigger(input, w, h); }, out_w, out_h);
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
  [[nodiscard]] const nv::select::SelectResolvedState* state_for(uint32_t node_id) const noexcept;
#if defined(_WIN32)
  [[nodiscard]] HWND hwnd_for(uint32_t node_id) const noexcept;
  void destroy_hwnd(Entry& e) noexcept;
  void create_hwnd(uint32_t node_id, Entry& e, bool rtl);
  void update_hwnd(Entry& e, const nv::win::WinNodeVisual& v, const nv::win::PaintFrame& frame, float scale);
#endif

 private:
  /// Border-box size of a hidden probe combo box fitting every trigger label. `false` off Windows,
  /// before a parent window is attached, or off its thread.
  bool probe_native_trigger(const NvLeafMeasureInput& input, float& out_w, float& out_h) const;

#if defined(_WIN32)
  template <class Handle, class SyncCtx, class Tree, class Owner>
  friend void nv::win_child::sync_rtl_child_controls(SyncCtx&, Tree&, Owner&);
#endif
  void erase_entry(uint32_t id);

#if defined(_WIN32)
  void reconcile_selection(Entry& e, bool force = false) noexcept;
  bool on_command(WPARAM wparam, LPARAM lparam);
  static LRESULT CALLBACK control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam, UINT_PTR node_id,
                                       DWORD_PTR self_ptr);

  HWND parent_ = nullptr;
  void (*on_tab_)(void*, bool) = nullptr;
  void* window_user_ = nullptr;
  uint16_t next_control_id_ = 7000u;
  bool busy_ = false;
  std::unordered_map<HWND, uint32_t> by_hwnd_;
  mutable HWND probe_ = nullptr;
  mutable HFONT probe_font_ = nullptr;
  mutable nv::win_child::FontKey probe_font_key_;
#endif
  mutable host::LeafNativeHeight native_h_;

  nv::win::NvWinHost* host_ = nullptr;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::select::SelectOptionsCache options_cache_;
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::select_windows
