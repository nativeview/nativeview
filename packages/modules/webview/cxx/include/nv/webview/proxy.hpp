// An authenticated HTTP proxy URL is a host-only ephemeral partition descriptor.
// Strip credentials before using any part as a store name or process argument.
#pragma once

#include <nv/webview/proxy_c.h>
#include <nv/webview/validation.hpp>

#include <optional>
#include <string>
#include <string_view>

namespace nv::webview_cxx {

struct Proxy {
  std::string user;
  std::string password;
  uint16_t port;
  std::string realm;
  std::string partition;

  [[nodiscard]] std::string endpoint() const {
    return "http://127.0.0.1:" + std::to_string(port);
  }

  [[nodiscard]] static std::optional<Proxy> parse(std::string_view value) {
    NvWebViewProxyParts parts{};
    if (!nv_webview_parse_proxy_uri(value.data(), value.size(), &parts)) return {};
    return Proxy{
        std::string(parts.user, parts.user_len),
        std::string(parts.password, parts.password_len),
        parts.port,
        std::string(parts.realm, parts.realm_len),
        std::string(parts.partition, parts.partition_len),
    };
  }
};

[[nodiscard]] inline bool is_guest_allowed_hostname(std::string_view host) noexcept {
  return nv_webview_is_guest_allowed_hostname(host.data(), host.size());
}

}  // namespace nv::webview_cxx
