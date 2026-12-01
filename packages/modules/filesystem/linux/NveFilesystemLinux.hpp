// Linux Direct-FFI Filesystem host leaf backed by canonical C11 `nve_filesystem_linux_core.{h,c}`
// (XDG standard paths + `org.freedesktop.portal.FileChooser` over pure GIO GDBus; zero GTK/Qt dep).
#pragma once

#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>

#include <cstdint>
#include <memory>

namespace nve::filesystem_linux {

class LinuxFilesystemHost final : public nve::hybrid::HybridFilesystemHost {
 public:
  LinuxFilesystemHost();
  ~LinuxFilesystemHost() override;

  LinuxFilesystemHost(const LinuxFilesystemHost&) = delete;
  LinuxFilesystemHost& operator=(const LinuxFilesystemHost&) = delete;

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

  struct State;

 private:
  std::shared_ptr<State> state_;
};

}  // namespace nve::filesystem_linux
