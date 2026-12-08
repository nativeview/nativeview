// Internal shared declaration for the `nv.button` Windows `WinNativeViewComponent` leaf.
#pragma once

#include <nv/button/windows/component.hpp>

#include <nv/windows/host.hpp>

#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/state.hpp>
#include <nv/win_child_hwnd.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <span>
#include <string>
#include <unordered_map>

namespace nv::button_windows {

class WinButtonComponent final : public nv::win::WinNativeViewComponent, public nv::win::WinNativeChildHook {
 public:
  struct Entry {
    nv::button::ButtonResolvedState state;
#if defined(_WIN32)
    HWND hwnd = nullptr;
    HFONT font = nullptr;
    nv::win_child::FontKey font_key;
    std::string label_sent;
    bool enabled_sent = true;
    bool is_submit = false;
    bool props_synced = false;
    uint32_t style_bg_sent = 0u;
    uint32_t style_fg_sent = 0u;
    uint32_t style_border_sent = 0u;
    float style_border_w_sent = 0.0f;
    float style_radius_sent = 0.0f;
    nv::win_child::PlacementState placement;
#endif
  };

  ~WinButtonComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BUTTON_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::button::measure_button_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override;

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
  [[nodiscard]] const nv::button::ButtonResolvedState* state_for(uint32_t node_id) const noexcept;
#if defined(_WIN32)
  [[nodiscard]] HWND hwnd_for(uint32_t node_id) const noexcept;
  void destroy_hwnd(Entry& e) noexcept;
#endif

 private:
  void erase_entry(uint32_t id);

#if defined(_WIN32)
  [[nodiscard]] uint32_t node_of(HWND control) const noexcept;
  void create_hwnd(uint32_t node_id, Entry& e, bool is_submit);
  void update_hwnd(Entry& e, const nv::win::WinNodeVisual& v, const nv::win::PaintFrame& frame, float scale);
  bool on_command(WPARAM wparam, LPARAM lparam);
  bool on_custom_draw(LPARAM lparam, intptr_t* out_result);
  static LRESULT CALLBACK control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam, UINT_PTR node_id,
                                       DWORD_PTR self_ptr);

  HWND parent_ = nullptr;
  void (*on_tab_)(void*, bool) = nullptr;
  void* window_user_ = nullptr;
  uint16_t next_control_id_ = 2000u;
  bool busy_ = false;
  std::unordered_map<HWND, uint32_t> by_hwnd_;
#endif

  nv::win::NvWinHost* host_ = nullptr;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::button_windows
