#include <nv/linking/windows/host.hpp>
#include <nv/linking/windows/ipc.hpp>
#include "core.h"

#include <memory>
#include <string>
#include <utility>

namespace nv::linking_win {

void WinLinkingHost::openUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  intptr_t shell_rc = 0;
  const int32_t st = nv_linking_win_open_url(
      owner_hwnd_.load(std::memory_order_acquire),
      reinterpret_cast<const uint8_t*>(url.data()),
      url.size(),
      &shell_rc);
  if (st != NV_LINKING_WIN_OK) {
    if (st == NV_LINKING_WIN_IO_ERROR && shell_rc != 0) {
      throw nv::host::DirectError(
          st, "Win32 ShellExecuteW failed (" + std::to_string(shell_rc) + ")");
    }
    throw nv::host::DirectError(st, "Win32 linking openUrl failed");
  }
}

bool WinLinkingHost::canOpenUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nv_linking_win_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NV_LINKING_WIN_OK) {
    throw nv::host::DirectError(st, "Win32 linking canOpenUrl failed");
  }
  return can != 0u;
}

std::optional<std::string_view> validate_copydata_payload(
    uintptr_t dw_data, std::span<const uint8_t> data) noexcept {
  size_t start = 0u;
  size_t len = 0u;
  if (nv_linking_win_validate_copydata_payload(
          dw_data, data.data(), data.size(), &start, &len) == 0u) {
    return std::nullopt;
  }
  return std::string_view(reinterpret_cast<const char*>(data.data() + start), len);
}

bool forward_url_to_instance(std::string_view channel_name, std::string_view url) {
  std::string ch(channel_name);
  const char* ch_ptr = ch.empty() ? nullptr : ch.c_str();
  return nv_linking_win_forward_url(
             ch_ptr, reinterpret_cast<const uint8_t*>(url.data()), url.size()) ==
         NV_LINKING_WIN_OK;
}

struct InboundUrlListener::Impl {
  Callback on_url;
  NvLinkingWinUrlHook* hook = nullptr;

  static void trampoline(void* ctx, const uint8_t* ptr, size_t len) {
    auto* self = static_cast<Impl*>(ctx);
    if (self == nullptr || !self->on_url || ptr == nullptr || len == 0u) return;
    self->on_url(std::string_view(reinterpret_cast<const char*>(ptr), len));
  }

  ~Impl() noexcept {
    if (hook != nullptr) {
      nv_linking_win_uninstall_inbound_hook(hook);
      hook = nullptr;
    }
  }
};

InboundUrlListener::InboundUrlListener() noexcept = default;
InboundUrlListener::~InboundUrlListener() noexcept = default;
InboundUrlListener::InboundUrlListener(InboundUrlListener&& other) noexcept = default;
InboundUrlListener& InboundUrlListener::operator=(InboundUrlListener&& other) noexcept = default;

InboundUrlListener InboundUrlListener::install(std::string_view channel_name, Callback on_url) {
  InboundUrlListener listener;
  if (!on_url) return listener;
  auto impl = std::make_unique<Impl>();
  impl->on_url = std::move(on_url);
  std::string ch(channel_name);
  const char* ch_ptr = ch.empty() ? nullptr : ch.c_str();
  impl->hook = nv_linking_win_install_inbound_hook(ch_ptr, &Impl::trampoline, impl.get());
  if (impl->hook != nullptr) {
    listener.impl_ = std::move(impl);
  }
  return listener;
}

bool InboundUrlListener::valid() const noexcept {
  return impl_ != nullptr && impl_->hook != nullptr;
}

void InboundUrlListener::reset() noexcept {
  impl_.reset();
}

namespace {
struct LinkingWinAutoRegister {
  LinkingWinAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<WinLinkingHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    auto ensure_host = [shared_host, shared_mu]() -> std::shared_ptr<WinLinkingHost> {
      std::lock_guard<std::mutex> lock(*shared_mu);
      if (!*shared_host) *shared_host = std::make_shared<WinLinkingHost>();
      return *shared_host;
    };
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::LinkingProvider>(
        nv::hybrid::LinkingClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::hybrid::LinkingProvider> {
          return ensure_host();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::LinkingClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto host = ensure_host();
          auto hub = std::make_shared<nv::host::LocalEventHub>();
          host->set_event_sink(hub->direct_event_sink());
          return hub;
        });
  }
};
const LinkingWinAutoRegister g_linking_win_autoregister{};
}  // namespace

}  // namespace nv::linking_win

extern "C" void nv_linking_win_autoregister_anchor() noexcept {}
