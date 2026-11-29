// Qt 6 Direct-FFI Clipboard host leaf (`QGuiApplication::clipboard()`).
#pragma once

#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

#include <memory>

namespace nve::clipboard_qt {

/// Qt 6 `HybridClipboardHost` backed by `QGuiApplication::clipboard()`.
/// Calls on Qt's main thread execute inline; off-thread calls (`nve pair`, workers) marshal safely
/// onto the Qt application thread and abort cleanly with `NVE_MOD_CANCELLED` on shutdown.
class QtClipboardHost final : public nve::hybrid::HybridClipboardHost {
 public:
  explicit QtClipboardHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate = nullptr);
  ~QtClipboardHost() override = default;

  void set_dispatch_gate(std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept;

  std::optional<std::string> readText(NveSurfaceToken surface) override;
  void writeText(NveSurfaceToken surface, std::string_view text) override;
  bool hasText(NveSurfaceToken surface) override;
  void clear(NveSurfaceToken surface) override;
  void readTextAsync(
      NveSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;

 private:
  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
};

}  // namespace nve::clipboard_qt
