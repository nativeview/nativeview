#pragma once

#include <nv/context_menu/windows/component.hpp>

#include <nv/context_menu/accessory_layout.hpp>
#include <nv/context_menu/state.hpp>
#include <nv/windows/host.hpp>
#include <nv/windows/visual_tree.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <unordered_map>
#include <vector>

namespace nv::context_menu_windows {

class WinContextMenuComponent final : public nv::win::WinNativeViewComponent, public nv::win::WinNativeChildHook {
 public:
  struct Entry {
    nv::context_menu::ContextMenuResolvedState state;
    bool synced = false;
    float x = 0.0f, y = 0.0f, w = 0.0f, h = 0.0f;
  };
  struct MountedAccessory {
    uint32_t node_id = 0u;
    bool interactive = true;
    void *popup_hwnd = nullptr, *child_hwnd = nullptr, *orig_parent_hwnd = nullptr;
    int orig_x = 0, orig_y = 0, orig_w = 0, orig_h = 0;
    bool orig_visible = true;
  };
  ~WinContextMenuComponent() override;
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CONTEXT_MENU_KEY; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }
  void prepare_batch(const host::SceneReader&, const host::SceneTables&, const host::TableReader&,
                     std::span<const uint32_t>, std::span<const uint32_t>, std::span<const uint32_t>,
                     host::ResourceBinder&, host::ResourceLookup, bool) override;
  void mount_batch(nv::win::WinNativeSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<nv::win::WinNativeViewHandle>>, host::ResourceLookup) override;
  void sync_batch(nv::win::WinNativeSyncContext&, const host::SceneReader&, const host::SceneTables&,
                  const host::TableReader&, std::span<const host::SyncItem<nv::win::WinNativeViewHandle>>,
                  std::span<const uint32_t>) override;
  void unmount_batch(nv::win::WinNativeSyncContext&,
                     std::span<host::UnmountItem<nv::win::WinNativeViewHandle>>) override;
  void clear() noexcept override;
  void sync_native_children(nv::win::WinNativeSyncContext&, nv::win::NvWinVisualTree&) override;
  void detach_native_children() noexcept override;
  bool handle_parent_message(nv::win::WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) override;
  bool handle_menu_filter_message(uint32_t msg, uintptr_t wp, int sx, int sy);
  bool handle_a11y_action(nv::win::WinNativeSyncContext&, uint32_t, const nv::win::WinNativeA11yAction&) override;
  [[nodiscard]] nv::win::NvWinHost* host_ptr() const noexcept { return host_; }
  [[nodiscard]] float active_scale() const noexcept { return active_scale_; }
  void clear_subclassed_hwnd(void* hwnd) noexcept { if (subclassed_hwnd_ == hwnd) subclassed_hwnd_ = nullptr; }

 private:
  void install_parent_subclass(void* parent_hwnd) noexcept;
  void remove_parent_subclass() noexcept;
  void clear_active_scrub_owner() noexcept;
  void present_popup(nv::win::WinNativeSyncContext&, uint32_t, int, int, bool scrub_from_hold = false);
  void present_popup_logical(nv::win::WinNativeSyncContext&, uint32_t, float, float);
  void present_accessories(nv::win::WinNativeSyncContext&, uint32_t, int, int);
  void dismiss_accessories() noexcept;
  void dismiss_active_menu() noexcept;
  void dispatch_event(uint32_t node_id, uint32_t event_id, uint32_t w0 = 0u);
  [[nodiscard]] uint32_t hit_test_menu_target(float lx, float ly) const noexcept;
  [[nodiscard]] uint32_t accessory_node_at_screen(int screen_x, int screen_y) const noexcept;
  uint32_t dispatch_scrub(NvInteractionEvent kind, int screen_x, int screen_y, uint32_t node);

  nv::win::NvWinHost* host_ = nullptr;
  nv::win::NvWinVisualTree* tree_ = nullptr;
  void *subclassed_hwnd_ = nullptr, *active_parent_hwnd_ = nullptr;
  float active_scale_ = 1.0f;
  nv::context_menu::ContextMenuCache cache_;
  std::unordered_map<uint32_t, Entry> entries_;
  std::vector<uint32_t> paint_order_;
  uint32_t active_menu_node_id_ = 0u;
  bool scrub_active_ = false, suppress_next_contextmenu_ = false;
  uint64_t suppress_contextmenu_until_ms_ = 0u;
  std::vector<MountedAccessory> active_accessories_;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
};

}  // namespace nv::context_menu_windows
