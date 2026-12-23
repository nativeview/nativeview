// GTK4 Direct-FFI Filesystem host leaf (GLib XDG standard paths + async `GtkFileDialog`).
#pragma once

#include <gtk/gtk.h>
#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>

#include <memory>

namespace nv::filesystem_gtk {

/// GTK4 `FilesystemProvider` backed by GLib XDG standard directories and non-blocking async
/// `GtkFileDialog` with `GCancellable` request cancellation.
class GtkFilesystemHost final : public nv::hybrid::FilesystemProvider {
 public:
  explicit GtkFilesystemHost(
      GtkWindow* parent = nullptr,
      std::shared_ptr<nv::os_modules::UiDispatchGate> gate = nullptr);
  ~GtkFilesystemHost() override;

  GtkFilesystemHost(const GtkFilesystemHost&) = delete;
  GtkFilesystemHost& operator=(const GtkFilesystemHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nv::os_modules::UiDispatchGate> gate) noexcept;

  /// Updates the transient parent window for dialogs (`nullptr` clears; tracked via `GWeakRef`).
  void set_parent_window(GtkWindow* parent) noexcept;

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

}  // namespace nv::filesystem_gtk
