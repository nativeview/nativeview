// Win32 Direct-FFI Filesystem host leaf (`SHGetKnownFolderPath` + COM STA async `IFileOpenDialog` / `IFileSaveDialog`).
#pragma once

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>

#include <atomic>
#include <memory>

namespace nv::filesystem_win {

/// Win32 `FilesystemProvider` backed by `SHGetKnownFolderPath` and non-blocking async
/// `IFileOpenDialog` / `IFileSaveDialog` running on a dedicated COM STA worker thread with
/// explicit `WM_CLOSE` cancellation.
class WinFilesystemHost final : public nv::hybrid::FilesystemProvider {
 public:
  explicit WinFilesystemHost(void* owner_hwnd = nullptr);
  ~WinFilesystemHost() override;

  WinFilesystemHost(const WinFilesystemHost&) = delete;
  WinFilesystemHost& operator=(const WinFilesystemHost&) = delete;

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }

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
  std::atomic<void*> owner_hwnd_{nullptr};
  std::shared_ptr<State> state_;
};

}  // namespace nv::filesystem_win
