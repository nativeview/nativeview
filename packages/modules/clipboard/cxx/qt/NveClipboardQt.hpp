// Qt 6 Direct-FFI Clipboard host leaf (`QGuiApplication::clipboard()`).
#pragma once

#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>

namespace nve::clipboard_qt {

/// Qt 6 `HybridClipboardHost` backed by `QGuiApplication::clipboard()`.
/// Synchronous ops call `QClipboard` directly; `readTextAsync` completes inline with zero thread spawn.
class QtClipboardHost final : public nve::hybrid::HybridClipboardHost {
 public:
  QtClipboardHost() = default;
  ~QtClipboardHost() override = default;

  std::optional<std::string> readText(NveSurfaceToken surface) override;
  void writeText(NveSurfaceToken surface, std::string_view text) override;
  bool hasText(NveSurfaceToken surface) override;
  void clear(NveSurfaceToken surface) override;
  void readTextAsync(
      NveSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;
};

}  // namespace nve::clipboard_qt
