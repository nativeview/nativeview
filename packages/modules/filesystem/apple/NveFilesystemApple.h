#pragma once

#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>

#include <cstdint>
#include <memory>

namespace nve::filesystem::apple {

/// Apple (macOS `NSFileManager`/`NSOpenPanel`/`NSSavePanel` & iOS `NSFileManager`/
/// `UIDocumentPickerViewController`) Direct-FFI Filesystem host leaf.
class AppleFilesystemHost final : public nve::hybrid::HybridFilesystemHost {
 public:
  AppleFilesystemHost();
  ~AppleFilesystemHost() override;

  AppleFilesystemHost(const AppleFilesystemHost&) = delete;
  AppleFilesystemHost& operator=(const AppleFilesystemHost&) = delete;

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

}  // namespace nve::filesystem::apple
