#pragma once

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>

#include <atomic>
#include <cstdint>
#include <memory>
#include <mutex>

struct NvFsAppleHost;

namespace nv::filesystem::apple {

/// Apple (macOS `NSFileManager`/`NSOpenPanel`/`NSSavePanel` & iOS `NSFileManager`/
/// `UIDocumentPickerViewController`) Direct-FFI Filesystem host leaf backed by canonical
/// `NativeViewFilesystemAppleCore`.
class AppleFilesystemHost final : public nv::hybrid::FilesystemProvider {
 public:
  AppleFilesystemHost();
  ~AppleFilesystemHost() override;

  AppleFilesystemHost(const AppleFilesystemHost&) = delete;
  AppleFilesystemHost& operator=(const AppleFilesystemHost&) = delete;

  /// Optional parent `NSWindow*` (macOS sheet modal) or `UIViewController*` (iOS presenter).
  void set_parent_handle(void* handle) noexcept {
    parent_handle_.store(handle, std::memory_order_release);
  }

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

 private:
  std::shared_ptr<NvFsAppleHost> ensure_core() noexcept;

  std::mutex core_mu_;
  std::shared_ptr<NvFsAppleHost> core_;
  std::atomic<void*> parent_handle_{nullptr};
};

}  // namespace nv::filesystem::apple
