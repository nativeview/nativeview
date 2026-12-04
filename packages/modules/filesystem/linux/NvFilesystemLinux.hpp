// Linux Direct-FFI Filesystem host leaf backed by canonical C11 `nv_filesystem_linux_core.{h,c}`
// (XDG standard paths + `org.freedesktop.portal.FileChooser` over pure GIO GDBus; zero GTK/Qt dep).
#pragma once

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>

#include <cstdint>
#include <memory>

namespace nv::filesystem_linux {

class LinuxFilesystemHost final : public nv::hybrid::HybridFilesystemHost {
 public:
  LinuxFilesystemHost();
  ~LinuxFilesystemHost() override;

  LinuxFilesystemHost(const LinuxFilesystemHost&) = delete;
  LinuxFilesystemHost& operator=(const LinuxFilesystemHost&) = delete;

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
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

  struct State;

 private:
  std::shared_ptr<State> state_;
};

}  // namespace nv::filesystem_linux
