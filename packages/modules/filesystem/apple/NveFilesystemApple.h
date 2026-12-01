#pragma once

#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>

#include <atomic>
#include <cstdint>

struct NveFsAppleHost;

namespace nve::filesystem::apple {

/// Apple (macOS `NSFileManager`/`NSOpenPanel`/`NSSavePanel` & iOS `NSFileManager`/
/// `UIDocumentPickerViewController`) Direct-FFI Filesystem host leaf backed by canonical
/// `NveFilesystemAppleCore`.
class AppleFilesystemHost final : public nve::hybrid::HybridFilesystemHost {
 public:
  AppleFilesystemHost();
  ~AppleFilesystemHost() override;

  AppleFilesystemHost(const AppleFilesystemHost&) = delete;
  AppleFilesystemHost& operator=(const AppleFilesystemHost&) = delete;

  /// Optional parent `NSWindow*` (macOS sheet modal) or `UIViewController*` (iOS presenter).
  void set_parent_handle(void* handle) noexcept {
    parent_handle_.store(handle, std::memory_order_release);
  }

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
  NveFsAppleHost* core_ = nullptr;
  std::atomic<void*> parent_handle_{nullptr};
};

}  // namespace nve::filesystem::apple
