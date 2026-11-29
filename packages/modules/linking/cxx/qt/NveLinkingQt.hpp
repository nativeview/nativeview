// Qt 6 Direct-FFI Linking host leaf (`QDesktopServices::openUrl` + `QEvent::FileOpen`).
#pragma once

#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/incoming_urls.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

#include <memory>
#include <optional>
#include <string>
#include <string_view>

namespace nve::linking_qt {

/// Qt 6 `HybridLinkingHost` backed by `QDesktopServices::openUrl`, native URL-scheme capability
/// probing, and a `QCoreApplication` event filter queueing `QEvent::FileOpen` URLs on the shared
/// `IncomingUrls` path (queue, then `url_received` wake-up).
class QtLinkingHost final : public nve::hybrid::HybridLinkingHost {
 public:
  explicit QtLinkingHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate = nullptr);
  ~QtLinkingHost() override;

  QtLinkingHost(const QtLinkingHost&) = delete;
  QtLinkingHost& operator=(const QtLinkingHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept;
  void set_event_sink(NveDirectEventSink sink) noexcept { incoming_.set_sink(sink); }

  /// Installs (or removes) the `QEvent::FileOpen` filter on `QCoreApplication::instance()`.
  void install_app_event_filter();
  void remove_app_event_filter() noexcept;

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
  class FileOpenFilter;

  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  nve::linking_cxx::IncomingUrls incoming_;
  std::unique_ptr<FileOpenFilter> filter_;
};

}  // namespace nve::linking_qt
