// Internal shared declaration for the `nv.progress` Windows `WinNativeViewComponent` leaf.
#pragma once

#include <nv/progress/windows/component.hpp>

#include <nv/windows/host.hpp>

#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/progress/state.hpp>
#include <nv/win_child_hwnd.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <optional>
#include <span>
#include <unordered_map>

namespace nv::progress_windows {

class WinProgressComponent final : public nv::win::WinNativeViewComponent, public nv::win::WinNativeChildHook {
 public:
  struct Entry {
    nv::progress::ProgressResolvedState state;
#if defined(_WIN32)
    HWND hwnd = nullptr;
    bool indeterminate_sent = false;
    bool marquee_running = false;
    bool theme_disabled = false;
    int step_sent = -1;
    std::optional<uint32_t> tint_sent;
    bool props_synced = false;
    nv::win_child::PlacementState placement;
#endif
  };

  ~WinProgressComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_PROGRESS_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::progress::measure_progress_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  void mount_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<nv::win::WinNativeViewHandle>> items, host::ResourceLookup) override;

  void sync_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<nv::win::WinNativeViewHandle>> items,
                  std::span<const uint32_t> detached_owners) override;

  void unmount_batch(nv::win::WinNativeSyncContext&,
                     std::span<host::UnmountItem<nv::win::WinNativeViewHandle>> items) override;

  void clear() noexcept override;

  // --- WinNativeChildHook ----------------------------------------------------------------------
  void sync_native_children(nv::win::WinNativeSyncContext& ctx, nv::win::NvWinVisualTree& tree) override;
  void detach_native_children() noexcept override;

  // --- Introspection ---------------------------------------------------------------------------
  [[nodiscard]] size_t count() const noexcept { return entries_.size(); }
  [[nodiscard]] const nv::progress::ProgressResolvedState* state_for(uint32_t node_id) const noexcept;
#if defined(_WIN32)
  [[nodiscard]] HWND hwnd_for(uint32_t node_id) const noexcept;
  void destroy_hwnd(Entry& e) noexcept;
#endif

 private:
  void erase_entry(uint32_t id);

#if defined(_WIN32)
  void create_hwnd(uint32_t node_id, Entry& e, bool indeterminate);
  void update_hwnd(Entry& e, const nv::win::PaintFrame& frame, float scale, int64_t now_s);
  static LRESULT CALLBACK control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam, UINT_PTR node_id,
                                       DWORD_PTR self_ptr);

  HWND parent_ = nullptr;
  uint16_t next_control_id_ = 4000u;
  std::unordered_map<HWND, uint32_t> by_hwnd_;
#endif

  nv::win::NvWinHost* host_ = nullptr;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::progress_windows
