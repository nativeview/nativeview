// Qt 6 Direct-FFI Filesystem host leaf (`QStandardPaths` + non-blocking `QFileDialog::open()`).
#pragma once

#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>

#include <memory>

class QWidget;

namespace nve::filesystem_qt {

/// Qt 6 `HybridFilesystemHost` backed by `QStandardPaths` and non-blocking `QFileDialog::open()`
/// with explicit request cancellation via `QFileDialog::reject()`.
class QtFilesystemHost final : public nve::hybrid::HybridFilesystemHost {
 public:
  explicit QtFilesystemHost(QWidget* parent = nullptr);
  ~QtFilesystemHost() override;

  QtFilesystemHost(const QtFilesystemHost&) = delete;
  QtFilesystemHost& operator=(const QtFilesystemHost&) = delete;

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

 private:
  struct State;

  std::shared_ptr<State> state_;
};

}  // namespace nve::filesystem_qt
