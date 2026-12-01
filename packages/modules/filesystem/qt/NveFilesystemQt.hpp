// Qt 6 Direct-FFI Filesystem host leaf (`QStandardPaths` + non-blocking `QFileDialog::open()`).
#pragma once

#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

#include <memory>

class QWidget;

namespace nve::filesystem_qt {

/// Qt 6 `HybridFilesystemHost` backed by `QStandardPaths` and non-blocking `QFileDialog::open()`
/// with explicit request cancellation via `QFileDialog::reject()`, UI-thread marshaling, and
/// parent-destruction safety via `QObject::destroyed`.
class QtFilesystemHost final : public nve::hybrid::HybridFilesystemHost {
 public:
  explicit QtFilesystemHost(
      QWidget* parent = nullptr,
      std::shared_ptr<nve::os_modules::UiDispatchGate> gate = nullptr);
  ~QtFilesystemHost() override;

  QtFilesystemHost(const QtFilesystemHost&) = delete;
  QtFilesystemHost& operator=(const QtFilesystemHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept;
  void set_parent_widget(QWidget* parent) noexcept;

  std::string standardPath(NveSurfaceToken surface, nve::hybrid::StandardPathKind kind) override;
  void pickFiles(
      NveSurfaceToken surface,
      uint64_t request_id,
      const nve::hybrid::FilePickerOptions& opts,
      std::function<void(int32_t, std::vector<std::string>)> on_done) override;
  void saveFile(
      NveSurfaceToken surface,
      uint64_t request_id,
      const nve::hybrid::SaveFileOptions& opts,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;
  void cancel(NveSurfaceToken surface, uint64_t request_id) override;

  struct State;  // Opaque; defined in NveFilesystemQt.cpp.

 private:
  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  std::shared_ptr<State> state_;
};

}  // namespace nve::filesystem_qt
