// Win32 Direct-FFI Filesystem host leaf (`SHGetKnownFolderPath` + COM STA async `IFileOpenDialog` / `IFileSaveDialog`).
#pragma once

#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>

#include <atomic>
#include <memory>

namespace nve::filesystem_win {

/// Win32 `HybridFilesystemHost` backed by `SHGetKnownFolderPath` and non-blocking async
/// `IFileOpenDialog` / `IFileSaveDialog` running on a dedicated COM STA worker thread with
/// explicit `WM_CLOSE` cancellation.
class WinFilesystemHost final : public nve::hybrid::HybridFilesystemHost {
 public:
  explicit WinFilesystemHost(void* owner_hwnd = nullptr);
  ~WinFilesystemHost() override;

  WinFilesystemHost(const WinFilesystemHost&) = delete;
  WinFilesystemHost& operator=(const WinFilesystemHost&) = delete;

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }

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

  struct State;  // Opaque; defined in NveFilesystemWin.cpp.

 private:
  std::atomic<void*> owner_hwnd_{nullptr};
  std::shared_ptr<State> state_;
};

}  // namespace nve::filesystem_win
