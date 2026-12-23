// Qt 6 Direct-FFI Filesystem host leaf (`QStandardPaths` + non-blocking `QFileDialog::open()`).
#pragma once

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>

#include <memory>

class QWidget;

namespace nv::filesystem_qt {

/// Qt 6 `FilesystemProvider` backed by `QStandardPaths` and non-blocking `QFileDialog::open()`
/// with explicit request cancellation via `QFileDialog::reject()`, UI-thread marshaling, and
/// parent-destruction safety via `QObject::destroyed`.
class QtFilesystemHost final : public nv::hybrid::FilesystemProvider {
 public:
  explicit QtFilesystemHost(
      QWidget* parent = nullptr,
      std::shared_ptr<nv::os_modules::UiDispatchGate> gate = nullptr);
  ~QtFilesystemHost() override;

  QtFilesystemHost(const QtFilesystemHost&) = delete;
  QtFilesystemHost& operator=(const QtFilesystemHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nv::os_modules::UiDispatchGate> gate) noexcept;
  void set_parent_widget(QWidget* parent) noexcept;

  nv::hybrid::FilesystemCapabilities capabilities(NvSurfaceToken surface) override;
  std::string standardPath(NvSurfaceToken surface, nv::hybrid::StandardPathKind kind) override;
  void pickFiles(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::FilePickerOptions& opts,
      std::function<void(int32_t, std::vector<std::string>)> on_done) override;
  void saveFile(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::SaveFileOptions& opts,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;
  void readFile(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view uri,
      std::function<void(int32_t, std::vector<uint8_t>)> on_done) override;
  void writeFile(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view uri,
      std::span<const uint8_t> data,
      std::function<void(int32_t)> on_done) override;
  void deleteFile(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view uri,
      std::function<void(int32_t)> on_done) override;
  void persistGrant(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view uri,
      nv::hybrid::AccessMode mode,
      std::function<void(int32_t, std::string)> on_done) override;
  void resolveGrant(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view token,
      std::function<void(int32_t, std::string)> on_done) override;
  void checkGrant(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view uri,
      nv::hybrid::AccessMode mode,
      std::function<void(int32_t, nv::hybrid::GrantState)> on_done) override;
  void requestGrant(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view uri,
      nv::hybrid::AccessMode mode,
      std::function<void(int32_t, nv::hybrid::GrantState)> on_done) override;
  void releaseGrant(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view token,
      std::function<void(int32_t)> on_done) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

  struct State;  // Opaque; defined in Core.cpp.

 private:
  std::shared_ptr<nv::os_modules::UiDispatchGate> gate_;
  std::shared_ptr<State> state_;
};

}  // namespace nv::filesystem_qt
