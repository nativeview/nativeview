// GTK4 Direct-FFI Clipboard host leaf (`GdkClipboard`, Linux-only; macOS uses `AppleClipboardHost`).
#pragma once

#include <gtk/gtk.h>
#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

#include <memory>

namespace nve::clipboard_gtk {

/// GTK4 `HybridClipboardHost` backed by `GdkClipboard`.
///
/// - `writeText` / `clear` / `hasText` operate directly on `GdkClipboard`.
/// - `readText` serves local clipboard text synchronously via `GdkContentProvider` without
///   re-entering the GLib main loop, and honestly returns `NVE_MOD_UNSUPPORTED` for remote
///   clipboards (callers should prefer `readTextAsync`).
/// - `readTextAsync` uses `gdk_clipboard_read_text_async` with `GCancellable` cancellation.
/// - `writeTextAsync` dispatches onto the GTK main context with `request_id` cancellation.
class GtkClipboardHost final : public nve::hybrid::HybridClipboardHost {
 public:
  explicit GtkClipboardHost(
      GdkDisplay* display = nullptr,
      std::shared_ptr<nve::os_modules::UiDispatchGate> gate = nullptr);
  ~GtkClipboardHost() override;

  GtkClipboardHost(const GtkClipboardHost&) = delete;
  GtkClipboardHost& operator=(const GtkClipboardHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept;

  std::optional<std::string> readText(NveSurfaceToken surface) override;
  void writeText(NveSurfaceToken surface, std::string_view text) override;
  bool hasText(NveSurfaceToken surface) override;
  void clear(NveSurfaceToken surface) override;
  void readTextAsync(
      NveSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;
  void writeTextAsync(
      NveSurfaceToken surface,
      uint64_t request_id,
      std::string_view text,
      std::function<void(int32_t)> on_done) override;
  void cancel(NveSurfaceToken surface, uint64_t request_id) override;

  struct State;  // Opaque; defined in NveClipboardGtk.cpp.

 private:
  [[nodiscard]] GdkClipboard* clipboard() const noexcept;

  GdkDisplay* display_ = nullptr;
  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  std::shared_ptr<State> state_;
};

}  // namespace nve::clipboard_gtk
