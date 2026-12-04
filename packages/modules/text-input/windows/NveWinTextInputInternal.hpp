// Internal shared declaration for the `nve.text_input` Windows `WinNativeViewComponent` leaf.
#pragma once

#include <nve/text_input/windows/text_input_component.hpp>

#include "NveWinHost.hpp"

#include <nve/text_input/controlled_text.hpp>
#include <nve/text_input/nve_text_input_tables.generated.h>
#include <nve/text_input/text_input_state.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <span>
#include <string>
#include <unordered_map>

namespace nve::text_input_windows {

class WinTextInputComponent final : public nve::win::WinNativeViewComponent, public nve::win::WinNativeChildHook {
 public:
#if defined(_WIN32)
  struct FontKey {
    std::string family;
    LONG height = 0;
    uint16_t weight = 0u;
    uint8_t style = 0u;
    uint8_t decoration = 0u;
    bool valid = false;
    friend bool operator==(const FontKey&, const FontKey&) noexcept = default;
  };
#endif

  struct Field {
    nve::text_input::TextInputSnapshot snap;
    nve::text_input::ControlledText control;
    bool composing = false;
    bool pending_change_after_compose = false;
#if defined(_WIN32)
    HWND hwnd = nullptr;
    HFONT font = nullptr;
    HBRUSH background = nullptr;
    COLORREF text_color = 0;
    COLORREF background_color = 0;
    FontKey font_key;
    std::string placeholder;
    uint32_t limit_sent = 0u;
    bool read_only_sent = false;
    bool enabled_sent = true;
    bool props_synced = false;
    bool multiline = false;
    bool secure = false;
    bool visible = false;
    bool clipped = false;
    RECT placed{};
    RECT region{};
#endif
  };

  ~WinTextInputComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_TEXT_INPUT_KEY; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override;

  void mount_batch(nve::win::WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<nve::win::WinNativeViewHandle>> items) override;

  void sync_batch(nve::win::WinNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables&,
                  const host::TableReader& table, std::span<const host::SyncItem<nve::win::WinNativeViewHandle>> items,
                  std::span<const uint32_t> detached_owners) override;

  void unmount_batch(nve::win::WinNativeSyncContext&,
                     std::span<host::UnmountItem<nve::win::WinNativeViewHandle>> items) override;

  bool focus(nve::win::WinNativeSyncContext&, nve::win::WinNativeViewHandle& handle) override;
  void blur(nve::win::WinNativeSyncContext&, nve::win::WinNativeViewHandle&) override {}

  [[nodiscard]] bool captures_text_keys(const nve::win::WinNativeViewHandle&) const noexcept override { return true; }
  [[nodiscard]] bool is_composing(const nve::win::WinNativeViewHandle& handle) const noexcept override;
  void clear() noexcept override;

  // --- WinNativeChildHook ----------------------------------------------------------------------
  void sync_native_children(nve::win::WinNativeSyncContext& ctx, nve::win::NveWinVisualTree& tree) override;
  void detach_native_children() noexcept override;
  bool handle_parent_message(nve::win::WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                             intptr_t lparam, intptr_t* out_result) override;
  bool handle_a11y_action(nve::win::WinNativeSyncContext& ctx, uint32_t node_id,
                          const nve::win::WinNativeA11yAction& action) override;

  // --- Introspection ---------------------------------------------------------------------------
  [[nodiscard]] size_t count() const noexcept { return fields_.size(); }
  [[nodiscard]] const nve::text_input::TextInputSnapshot* snapshot_for(uint32_t node_id) const noexcept;
#if defined(_WIN32)
  [[nodiscard]] HWND hwnd_for(uint32_t node_id) const noexcept;
#endif

 private:
  void erase_field(uint32_t id);

#if defined(_WIN32)
  void destroy_hwnd(Field& f) noexcept;
  [[nodiscard]] uint32_t node_of(HWND control) const noexcept;
  void create_hwnd(uint32_t node_id, Field& f, bool multiline, bool secure);
  void update_hwnd(Field& f, const nve::win::WinNodeVisual& v, const nve::win::PaintFrame& frame, float scale);
  void place_hwnd(Field& f, const nve::win::PaintFrame& frame, float scale);
  void flush_controlled_change(uint32_t id, HWND control);
  bool on_command(WPARAM wparam, LPARAM lparam);
  HBRUSH on_ctl_color(HDC dc, HWND control);
  static LRESULT CALLBACK control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam, UINT_PTR node_id,
                                       DWORD_PTR self_ptr);

  HWND parent_ = nullptr;
  void (*on_tab_)(void*, bool) = nullptr;
  void* window_user_ = nullptr;
  uint16_t next_control_id_ = 1000u;
  bool busy_ = false;
  std::unordered_map<HWND, uint32_t> by_hwnd_;
#endif

  nve::win::NveWinHost* host_ = nullptr;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  std::unordered_map<uint32_t, Field> fields_;
};

#if defined(_WIN32)
std::string read_control_text_win32(HWND control);
#endif

}  // namespace nve::text_input_windows
