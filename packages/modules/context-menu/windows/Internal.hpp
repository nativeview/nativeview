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
    float x = 0.0f;
    float y = 0.0f;
    float w = 0.0f;
    float h = 0.0f;
  };

  struct MountedAccessory {
    void* popup_hwnd = nullptr;
    void* child_hwnd = nullptr;
    void* orig_parent_hwnd = nullptr;
    int orig_x = 0;
    int orig_y = 0;
    int orig_w = 0;
    int orig_h = 0;
    bool orig_visible = true;
  };

  ~WinContextMenuComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CONTEXT_MENU_KEY; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override;

  void mount_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader& scene,
                   const host::SceneTables& tables, std::span<host::MountItem<nv::win::WinNativeViewHandle>> items,
                   host::ResourceLookup resources) override;

  void sync_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader& scene,
                  const host::SceneTables& tables, const host::TableReader& table,
                  std::span<const host::SyncItem<nv::win::WinNativeViewHandle>> items,
                  std::span<const uint32_t> detached_owners) override;

  void unmount_batch(nv::win::WinNativeSyncContext& ctx,
                     std::span<host::UnmountItem<nv::win::WinNativeViewHandle>> items) override;

  void clear() noexcept override;

  void sync_native_children(nv::win::WinNativeSyncContext& ctx, nv::win::NvWinVisualTree& tree) override;
  void detach_native_children() noexcept override;
  bool handle_parent_message(nv::win::WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam, intptr_t lparam,
                             intptr_t* out_result) override;
  bool handle_a11y_action(nv::win::WinNativeSyncContext& ctx, uint32_t node_id,
                          const nv::win::WinNativeA11yAction& action) override;

 private:
  void present_popup(nv::win::WinNativeSyncContext& ctx, uint32_t node_id, int screen_x, int screen_y);
  void present_popup_logical(nv::win::WinNativeSyncContext& ctx, uint32_t node_id, float logical_x, float logical_y);
  void present_accessories(nv::win::WinNativeSyncContext& ctx, uint32_t node_id, int screen_x, int screen_y);
  void dismiss_accessories() noexcept;
  void dismiss_active_menu() noexcept;
  void dispatch_event(uint32_t node_id, uint32_t event_id, uint32_t w0 = 0u);

  nv::win::NvWinHost* host_ = nullptr;
  nv::win::NvWinVisualTree* tree_ = nullptr;
  nv::context_menu::ContextMenuCache cache_;
  std::unordered_map<uint32_t, Entry> entries_;
  std::vector<uint32_t> paint_order_;
  uint32_t active_menu_node_id_ = 0u;
  std::vector<MountedAccessory> active_accessories_;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
};

}  // namespace nv::context_menu_windows
