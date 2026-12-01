// GTK4 Direct-FFI Filesystem host leaf (GLib XDG standard paths + async `GtkFileDialog`).
#pragma once

#include <gtk/gtk.h>
#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

#include <memory>

namespace nve::filesystem_gtk {

/// GTK4 `HybridFilesystemHost` backed by GLib XDG standard directories and non-blocking async
/// `GtkFileDialog` with `GCancellable` request cancellation.
class GtkFilesystemHost final : public nve::hybrid::HybridFilesystemHost {
 public:
  explicit GtkFilesystemHost(
      GtkWindow* parent = nullptr,
      std::shared_ptr<nve::os_modules::UiDispatchGate> gate = nullptr);
  ~GtkFilesystemHost() override;

  GtkFilesystemHost(const GtkFilesystemHost&) = delete;
  GtkFilesystemHost& operator=(const GtkFilesystemHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept;

  /// Updates the transient parent window for dialogs (`nullptr` clears; tracked via `GWeakRef`).
  void set_parent_window(GtkWindow* parent) noexcept;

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

  struct State;  // Opaque; defined in NveFilesystemGtk.cpp.

 private:
  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  std::shared_ptr<State> state_;
};

}  // namespace nve::filesystem_gtk
