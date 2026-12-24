#include "session.hpp"

#include "text.hpp"

namespace nv::http::windows {
namespace {

/// Allows exactly the TLS versions from `min` to `max` that the system knows.
int32_t restrict_tls(HINTERNET handle, uint8_t min, uint8_t max) {
  constexpr uint8_t kTls13 = 1;
  if (min > max) return NV_MOD_INVALID_ARG;
  const DWORD tls12 = min < kTls13 ? WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 : 0;
  const DWORD tls13 = max >= kTls13 ? WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3 : 0;
  if (set_option(handle, WINHTTP_OPTION_SECURE_PROTOCOLS, tls12 | tls13)) return NV_MOD_OK;
  // Windows before 11 does not know TLS 1.3; the range still allows 1.2.
  if (tls12 != 0 && tls13 != 0 && set_option(handle, WINHTTP_OPTION_SECURE_PROTOCOLS, tls12)) {
    return NV_MOD_OK;
  }
  return NV_MOD_UNSUPPORTED;
}

HINTERNET open_handle(DWORD access, const wchar_t* proxy = WINHTTP_NO_PROXY_NAME) {
  return WinHttpOpen(nullptr, access, proxy, WINHTTP_NO_PROXY_BYPASS, WINHTTP_FLAG_ASYNC);
}

}  // namespace

DWORD enable_protocols(HINTERNET handle, DWORD wanted) {
  for (const DWORD protocols : {wanted, wanted & WINHTTP_PROTOCOL_FLAG_HTTP2}) {
    if (protocols != 0 && set_option(handle, WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, protocols)) return protocols;
  }
  return 0;
}

int32_t Session::open(const NvHttpTransportConfig& config, std::shared_ptr<Session>& out) {
  sweep_keys();
  auto session = std::make_shared<Session>();
  session->proxy_ = widen(config.proxy);
  session->handle_ = HttpHandle(
      !session->proxy_.empty()      ? open_handle(WINHTTP_ACCESS_TYPE_NAMED_PROXY, session->proxy_.c_str())
      : config.automatic_proxy != 0 ? open_handle(WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY)
                                    : open_handle(WINHTTP_ACCESS_TYPE_NO_PROXY));
  const HINTERNET handle = session->handle_.get();
  if (handle == nullptr) return NV_MOD_UNSUPPORTED;
  if (const int32_t status = restrict_tls(handle, config.tls_min, config.tls_max); status != NV_MOD_OK) {
    return status;
  }
  if (config.authorities_len > 0) {
    session->authorities_ = collect(config.authorities, config.authorities_len);
    if (!session->authorities_) return NV_MOD_INVALID_ARG;
  }
  if (const int32_t status = session->identity_.load(config.identity); status != NV_MOD_OK) return status;

  // The client applies its own limits and gives up by aborting the exchange.
  WinHttpSetTimeouts(handle, 0, 0, 0, 0);
  set_option(handle, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, INFINITE);
  // Improvements that older systems lack.
  enable_protocols(handle, WINHTTP_PROTOCOL_MASK);
  set_option(handle, WINHTTP_OPTION_IPV6_FAST_FALLBACK, TRUE);
  set_option(handle, WINHTTP_OPTION_ENABLE_HTTP2_PLUS_CLIENT_CERT, TRUE);
  // Connections belong to their session, which may have authenticated them.
  set_option(handle, WINHTTP_OPTION_DISABLE_GLOBAL_POOLING, TRUE);
  out = std::move(session);
  return NV_MOD_OK;
}

}  // namespace nv::http::windows

extern "C" uint8_t nv_http_win_protocols(void) {
  using namespace nv::http::windows;
  const HttpHandle probe(open_handle(WINHTTP_ACCESS_TYPE_NO_PROXY));
  return probe ? static_cast<uint8_t>(enable_protocols(probe.get(), WINHTTP_PROTOCOL_MASK)) : 0;
}
