// Internal shared declaration for the `nv.text_input` Windows `WinNativeViewComponent` leaf.
#pragma once

#include <nv/text_input/windows/component.hpp>
#include <nv/text_input/windows/spans.hpp>

#include <nv/windows/host.hpp>

#include <nv/text_input/controlled.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/rect.hpp>
#include <nv/text_input/state.hpp>
#include <nv/win_child_hwnd.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>

namespace nv::text_input_windows {

class WinTextInputComponent final : public nv::win::WinNativeViewComponent, public nv::win::WinNativeChildHook {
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
    nv::text_input::TextInputSnapshot snap;
    nv::text_input::ControlledText control;
    nv::text_input::ControlledSelection selection;
    nv::text_input::ControlledSelectionRect selection_rect;
    AppliedWinSpans spans;
    bool composing = false;
    bool pending_change_after_compose = false;
    uint16_t suppress_char_scan_code = 0u;
    bool listens_selection_rect = false;
    float last_scale = 1.0f;
#if defined(_WIN32)
    HWND hwnd = nullptr;
    HFONT font = nullptr;
    HBRUSH background = nullptr;
    COLORREF text_color = 0;
    COLORREF background_color = 0;
    COLORREF placeholder_color = RGB(128, 128, 128);
    FontKey font_key;
    std::wstring resolved_family;
    std::string placeholder;
    std::optional<uint32_t> placeholder_color_rgba;
    uint32_t limit_sent = 0u;
    bool read_only_sent = false;
    bool enabled_sent = true;
    bool props_synced = false;
    bool multiline = false;
    bool secure = false;
    bool is_rich = false;
    nv::win_child::PlacementState placement;
#endif
  };

  ~WinTextInputComponent() override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TEXT_INPUT_KEY; }

  // No `subtag`: multiline / secure / rich toggles recreate the control in place in
  // `sync_native_children`, which carries the user's selection and focus. A subtag would make the
  // host remount the node first and drop both.

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override;

  void mount_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<nv::win::WinNativeViewHandle>> items, host::ResourceLookup) override;

  void sync_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables&,
                  const host::TableReader& table, std::span<const host::SyncItem<nv::win::WinNativeViewHandle>> items,
                  std::span<const uint32_t> detached_owners) override;

  void unmount_batch(nv::win::WinNativeSyncContext&,
                     std::span<host::UnmountItem<nv::win::WinNativeViewHandle>> items) override;

  bool focus(nv::win::WinNativeSyncContext&, nv::win::WinNativeViewHandle& handle) override;
  void blur(nv::win::WinNativeSyncContext&, nv::win::WinNativeViewHandle&) override {}

  [[nodiscard]] bool captures_text_keys(const nv::win::WinNativeViewHandle&) const noexcept override { return true; }
  [[nodiscard]] bool is_composing(const nv::win::WinNativeViewHandle& handle) const noexcept override;
  void clear() noexcept override;

  // --- WinNativeChildHook ----------------------------------------------------------------------
  void sync_native_children(nv::win::WinNativeSyncContext& ctx, nv::win::NvWinVisualTree& tree) override;
  void detach_native_children() noexcept override;
  bool handle_parent_message(nv::win::WinNativeSyncContext& ctx, uint32_t msg, uintptr_t wparam,
                             intptr_t lparam, intptr_t* out_result) override;
  bool handle_a11y_action(nv::win::WinNativeSyncContext& ctx, uint32_t node_id,
                          const nv::win::WinNativeA11yAction& action) override;

  // --- Introspection ---------------------------------------------------------------------------
  [[nodiscard]] size_t count() const noexcept { return fields_.size(); }
  [[nodiscard]] const nv::text_input::TextInputSnapshot* snapshot_for(uint32_t node_id) const noexcept;
  [[nodiscard]] const nv::text_input::DecodedTextInputSpans* spans_for(uint32_t node_id) const noexcept;
#if defined(_WIN32)
  [[nodiscard]] HWND hwnd_for(uint32_t node_id) const noexcept;
#endif

 private:
  void erase_field(uint32_t id);

#if defined(_WIN32)
  /// Selection I/O adapter (`nv::text_input` leaf steps) over a field's `EDIT` / `RICHEDIT50W`.
  struct SelectionIo {
    WinTextInputComponent& self;
    Field& f;
    [[nodiscard]] std::string text() const;
    [[nodiscard]] nv::text_input::TextSelection read(std::string_view displayed_lf) const;
    void write(std::string_view displayed_lf, nv::text_input::TextSelection clamped) const;
  };
  [[nodiscard]] SelectionIo selection_io(Field& f) noexcept { return SelectionIo{*this, f}; }

  void destroy_hwnd(Field& f) noexcept;
  [[nodiscard]] uint32_t node_of(HWND control) const noexcept;
  void create_hwnd(uint32_t node_id, Field& f, bool multiline, bool secure, bool wants_rich);
  void update_hwnd(uint32_t node_id, Field& f, const nv::win::WinNodeVisual& v, const nv::win::PaintFrame& frame,
                   float scale);
  void sync_field_spans(uint32_t node_id, Field& f, bool force_apply = false);
  [[nodiscard]] nv::text_input::TextSelection read_control_selection(const Field& f,
                                                                     std::string_view displayed_lf) const noexcept;
  void apply_control_selection(Field& f, std::string_view displayed_lf, nv::text_input::TextSelection clamped) noexcept;
  void composition_cancelled(Field& f);
  bool dispatch_a11y_change(uint32_t node_id, Field& f, const std::string& text, uint32_t caret_u8);
  void maybe_emit_selection_change(uint32_t id, HWND control);
  void maybe_emit_selection_rect(uint32_t id, HWND control, uint32_t qstart, uint32_t qend, uint32_t qgen);
  void emit_live_selection_rect(uint32_t id, HWND control);
  void flush_controlled_change(uint32_t id, HWND control);
  bool on_command(WPARAM wparam, LPARAM lparam);
  bool on_notify(LPARAM lparam);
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

  nv::win::NvWinHost* host_ = nullptr;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::text_input::TextInputSpansCache spans_cache_;
  std::unordered_map<uint32_t, Field> fields_;
};

#if defined(_WIN32)
std::string read_control_text_win32(HWND control);
std::wstring to_control_text(std::string_view utf8);
#endif

}  // namespace nv::text_input_windows
