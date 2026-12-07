// Qt 6 Direct-FFI Clipboard host leaf (`QGuiApplication::clipboard()`, Linux-only;
// macOS uses `AppleClipboardHost`, Windows uses `WinClipboardHost`).
#pragma once

#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>

#include <memory>

namespace nv::clipboard_qt {

/// Qt 6 `HybridClipboardHost` backed by `QGuiApplication::clipboard()`.
/// Calls on Qt's main thread execute inline; off-thread calls (`nv pair`, workers) marshal safely
/// onto the Qt application thread and abort cleanly with `NV_MOD_CANCELLED` on shutdown or cancel.
class QtClipboardHost final : public nv::hybrid::HybridClipboardHost {
 public:
  explicit QtClipboardHost(std::shared_ptr<nv::os_modules::UiDispatchGate> gate = nullptr);
  ~QtClipboardHost() override;

  QtClipboardHost(const QtClipboardHost&) = delete;
  QtClipboardHost& operator=(const QtClipboardHost&) = delete;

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
  std::shared_ptr<nv::os_modules::UiDispatchGate> gate_;
  std::shared_ptr<State> state_;
};

}  // namespace nv::clipboard_qt
