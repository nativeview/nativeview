#pragma once

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>

#include <atomic>
#include <cstdint>
#include <mutex>

struct NvFsAppleHost;

namespace nv::filesystem::apple {

/// Apple (macOS `NSFileManager`/`NSOpenPanel`/`NSSavePanel` & iOS `NSFileManager`/
/// `UIDocumentPickerViewController`) Direct-FFI Filesystem host leaf backed by canonical
/// `NativeViewFilesystemAppleCore`.
class AppleFilesystemHost final : public nv::hybrid::HybridFilesystemHost {
 public:
  AppleFilesystemHost();
  ~AppleFilesystemHost() override;

  AppleFilesystemHost(const AppleFilesystemHost&) = delete;
  AppleFilesystemHost& operator=(const AppleFilesystemHost&) = delete;

  /// Optional parent `NSWindow*` (macOS sheet modal) or `UIViewController*` (iOS presenter).
  void set_parent_handle(void* handle) noexcept {
    parent_handle_.store(handle, std::memory_order_release);
  }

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

 private:
  NvFsAppleHost* ensure_core() noexcept;

  std::mutex core_mu_;
  std::atomic<NvFsAppleHost*> core_{nullptr};
  std::atomic<void*> parent_handle_{nullptr};
};

}  // namespace nv::filesystem::apple
