// Qt 6 Direct-FFI Linking host leaf (`QDesktopServices::openUrl` + `QEvent::FileOpen`).
#pragma once

#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/linking_validate.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>

namespace nve::linking_qt {

/// Qt 6 `HybridLinkingHost` backed by `QDesktopServices::openUrl`, native URL-scheme capability
/// probing, and a `QCoreApplication` event filter translating `QEvent::FileOpen` into
/// `LinkingHostRegistration::pushUrlReceived`.
class QtLinkingHost final : public nve::hybrid::HybridLinkingHost {
 public:
  explicit QtLinkingHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate = nullptr);
  ~QtLinkingHost() override;

  QtLinkingHost(const QtLinkingHost&) = delete;
  QtLinkingHost& operator=(const QtLinkingHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept;
  void set_event_sink(NveDirectEventSink sink, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept;
  void set_initial_url(std::optional<std::string> url);

  /// Installs (or removes) the `QEvent::FileOpen` filter on `QCoreApplication::instance()`.
  void install_app_event_filter();
  void remove_app_event_filter() noexcept;

  /// Validates, enqueues onto the bounded FIFO queue, and pushes an incoming deep-link URL to
  /// subscribed surfaces (if an event sink is attached).
  int32_t deliver_incoming_url(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u});

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;
  std::optional<std::string> initialUrl(NveSurfaceToken surface) override;
  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override;

 private:
  class FileOpenFilter;

  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  mutable std::mutex mu_;
  std::optional<std::string> initial_url_;
  nve::linking_cxx::PendingUrlQueue pending_urls_;
  NveDirectEventSink event_sink_{nullptr, nullptr};
  NveSurfaceToken event_target_{0u, 0u};
  std::unique_ptr<FileOpenFilter> filter_;
};

}  // namespace nve::linking_qt
