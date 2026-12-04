// Win32 Direct-FFI Filesystem host leaf (`SHGetKnownFolderPath` + COM STA async `IFileOpenDialog` / `IFileSaveDialog`).
#pragma once

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>

#include <atomic>
#include <memory>

namespace nv::filesystem_win {

/// Win32 `HybridFilesystemHost` backed by `SHGetKnownFolderPath` and non-blocking async
/// `IFileOpenDialog` / `IFileSaveDialog` running on a dedicated COM STA worker thread with
/// explicit `WM_CLOSE` cancellation.
class WinFilesystemHost final : public nv::hybrid::HybridFilesystemHost {
 public:
  explicit WinFilesystemHost(void* owner_hwnd = nullptr);
  ~WinFilesystemHost() override;

  WinFilesystemHost(const WinFilesystemHost&) = delete;
  WinFilesystemHost& operator=(const WinFilesystemHost&) = delete;

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }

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

  struct State;  // Opaque; defined in NvFilesystemWin.cpp.

 private:
  std::atomic<void*> owner_hwnd_{nullptr};
  std::shared_ptr<State> state_;
};

}  // namespace nv::filesystem_win
