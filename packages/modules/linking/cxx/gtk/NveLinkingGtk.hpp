// GTK4 Direct-FFI Linking host leaf (`GtkUriLauncher` + `g_app_info_get_default_for_uri_scheme` + `GApplication::open`).
#pragma once

#include <gtk/gtk.h>
#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/linking_validate.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>

namespace nve::linking_gtk {

/// GTK4 `HybridLinkingHost` backed by `GtkUriLauncher`, GLib `GAppInfo` URI scheme lookup,
/// and `GApplication::open` -> `LinkingHostRegistration::pushUrlReceived`.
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
  void set_event_sink(NveDirectEventSink sink, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept;
  void set_initial_url(std::optional<std::string> url);

  /// Handles `GApplication::open` files, forwarding each valid URI via `url_received`.
  void handle_gapplication_open(GFile** files, gint n_files);

  /// Validates, enqueues onto the bounded FIFO queue, and pushes an incoming deep-link URL to
  /// subscribed surfaces (if an event sink is attached).
  int32_t deliver_incoming_url(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u});

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;
  std::optional<std::string> initialUrl(NveSurfaceToken surface) override;
  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override;

 private:
  [[nodiscard]] GtkWindow* ref_parent_window() noexcept;

  GWeakRef parent_ref_{};
  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  mutable std::mutex mu_;
  std::optional<std::string> initial_url_;
  nve::linking_cxx::PendingUrlQueue pending_urls_;
  NveDirectEventSink event_sink_{nullptr, nullptr};
  NveSurfaceToken event_target_{0u, 0u};
};

}  // namespace nve::linking_gtk
