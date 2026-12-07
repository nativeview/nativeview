// GTK4 Direct-FFI Clipboard host leaf (`GdkClipboard`, Linux-only; macOS uses `AppleClipboardHost`).
#pragma once

#include <gtk/gtk.h>
#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>

#include <memory>

namespace nv::clipboard_gtk {

/// GTK4 `HybridClipboardHost` backed by `GdkClipboard`.
///
/// - `writeText` / `clear` / `hasText` operate directly on `GdkClipboard`.
/// - `readText` serves local clipboard text synchronously via `GdkContentProvider` without
///   re-entering the GLib main loop, and honestly returns `NV_MOD_UNSUPPORTED` for remote
///   clipboards (callers should prefer `readTextAsync`).
/// - `readTextAsync` uses `gdk_clipboard_read_text_async` with `GCancellable` cancellation.
/// - `writeTextAsync` dispatches onto the GTK main context with `request_id` cancellation.
class GtkClipboardHost final : public nv::hybrid::HybridClipboardHost {
 public:
  explicit GtkClipboardHost(
      GdkDisplay* display = nullptr,
      std::shared_ptr<nv::os_modules::UiDispatchGate> gate = nullptr);
  ~GtkClipboardHost() override;

  GtkClipboardHost(const GtkClipboardHost&) = delete;
  GtkClipboardHost& operator=(const GtkClipboardHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nv::os_modules::UiDispatchGate> gate) noexcept;

  std::optional<std::string> readText(NvSurfaceToken surface) override;
  void writeText(NvSurfaceToken surface, std::string_view text) override;
  bool hasText(NvSurfaceToken surface) override;
  void clear(NvSurfaceToken surface) override;
  void readTextAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;
  void writeTextAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view text,
      std::function<void(int32_t)> on_done) override;
  std::optional<nv::hybrid::RichClipboardPayload> readRich(NvSurfaceToken surface) override;
  void writeRich(NvSurfaceToken surface, const nv::hybrid::RichClipboardPayload& payload) override;
  bool hasFormat(NvSurfaceToken surface, nv::hybrid::ClipboardFormat format) override;
  void readRichAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<nv::hybrid::RichClipboardPayload>)> on_done) override;
  void writeRichAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::RichClipboardPayload& payload,
      std::function<void(int32_t)> on_done) override;
  std::optional<std::vector<uint8_t>> readImagePng(NvSurfaceToken surface) override;
  void writeImagePng(NvSurfaceToken surface, std::span<const uint8_t> png) override;
  void readImagePngAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::vector<uint8_t>>)> on_done) override;
  void writeImagePngAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::span<const uint8_t> png,
      std::function<void(int32_t)> on_done) override;
  std::optional<std::vector<std::string>> readFiles(NvSurfaceToken surface) override;
  void writeFiles(NvSurfaceToken surface, const std::vector<std::string>& paths) override;
  void readFilesAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::vector<std::string>>)> on_done) override;
  void writeFilesAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      const std::vector<std::string>& paths,
      std::function<void(int32_t)> on_done) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

  struct State;  // Opaque; defined in Core.cpp.

 private:
  [[nodiscard]] GdkClipboard* clipboard() const noexcept;

  GdkDisplay* display_ = nullptr;
  std::shared_ptr<nv::os_modules::UiDispatchGate> gate_;
  std::shared_ptr<State> state_;
};

}  // namespace nv::clipboard_gtk
