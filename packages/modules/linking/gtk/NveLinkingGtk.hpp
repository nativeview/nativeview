// GTK4 Direct-FFI Linking host leaf (`GtkUriLauncher` + `g_app_info_get_default_for_uri_scheme` + `GApplication::open`).
#pragma once

#include <gtk/gtk.h>
#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/incoming_urls.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

#include <memory>
#include <optional>
#include <string>
#include <string_view>

namespace nve::linking_gtk {

/// GTK4 `HybridLinkingHost` backed by `GtkUriLauncher`, GLib `GAppInfo` URI scheme lookup,
/// and `GApplication::open` -> the shared `IncomingUrls` queue + `url_received` wake-up.
class GtkLinkingHost final : public nve::hybrid::HybridLinkingHost {
 public:
  explicit GtkLinkingHost(
      GtkWindow* parent = nullptr,
      std::shared_ptr<nve::os_modules::UiDispatchGate> gate = nullptr);
  ~GtkLinkingHost() override;

  GtkLinkingHost(const GtkLinkingHost&) = delete;
  GtkLinkingHost& operator=(const GtkLinkingHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept;
  void set_parent_window(GtkWindow* parent) noexcept;
  void set_event_sink(NveDirectEventSink sink) noexcept { incoming_.set_sink(sink); }

  /// Handles `GApplication::open` files: each valid URI is queued (broadcast) and wakes consumers.
  void handle_gapplication_open(GFile** files, gint n_files) noexcept;

  /// Queues an incoming deep link (broadcast unless `target` names a surface), then wakes it.
  int32_t deliver_incoming_url(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    return incoming_.deliver(url, target);
  }

  /// Drops a destroyed surface's targeted deep links.
  void discard_surface(uint32_t surface_id) noexcept { incoming_.discard_surface(surface_id); }

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;
  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override { return incoming_.take(surface); }

 private:
  [[nodiscard]] GtkWindow* ref_parent_window() noexcept;

  GWeakRef parent_ref_{};
  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  nve::linking_cxx::IncomingUrls incoming_;
};

}  // namespace nve::linking_gtk
